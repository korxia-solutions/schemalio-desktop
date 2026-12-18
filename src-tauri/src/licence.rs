//! Licence KORXIA dans SCHÉMALIO (étape S2).
//!
//! Tous les échanges avec le serveur de licences passent par ce module natif, jamais par la page :
//! - le secret du poste et le jeton de session sont rangés dans le trousseau du système
//!   (trousseau macOS, gestionnaire d'identifiants Windows) ;
//! - toute autorisation reçue est vérifiée avec la clé publique intégrée au programme (Ed25519) ;
//! - la page ne reçoit que ce qu'elle doit afficher (entreprise, compte, état de la session).

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::pkcs8::DecodePublicKey;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------------------------
// Configuration intégrée à la compilation (serveur + clé publique épinglée)
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    pub url: String,
    pub product: String,
    pub public_key_pem: String,
}

pub fn embedded_config() -> Config {
    serde_json::from_str(include_str!("../licence.json")).expect("licence.json invalide")
}

// ---------------------------------------------------------------------------------------------
// Vérification des autorisations signées (format KORXIA-LIC v2)
// ---------------------------------------------------------------------------------------------

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Vérifie signature, émetteur, clé, dates, logiciel et poste. Renvoie le contenu si tout est bon.
pub fn verify_token(token: &str, public_key_pem: &str, product: &str, device_id: &str, at: i64) -> Option<Value> {
    let mut parts = token.split('.');
    let (h, p, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(h).ok()?).ok()?;
    let payload: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).ok()?).ok()?;
    if header["alg"] != "EdDSA" || header["typ"] != "KORXIA-LIC" || header["v"] != 2 {
        return None;
    }
    let key = VerifyingKey::from_public_key_pem(public_key_pem).ok()?;
    let kid: String = Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()[..20].to_string();
    if header["kid"].as_str()? != kid {
        return None;
    }
    let sig = Signature::from_slice(&URL_SAFE_NO_PAD.decode(s).ok()?).ok()?;
    key.verify(format!("{h}.{p}").as_bytes(), &sig).ok()?;
    let (iat, exp) = (payload["iat"].as_i64()?, payload["exp"].as_i64()?);
    if !(iat - 300 <= at && at < exp) {
        return None;
    }
    if payload["iss"] != "KORXIA Solutions" || payload["product"] != product || payload["device_id"] != device_id {
        return None;
    }
    Some(payload)
}

// ---------------------------------------------------------------------------------------------
// Rangement des secrets
// ---------------------------------------------------------------------------------------------

pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str);
}

/// Trousseau macOS / gestionnaire d'identifiants Windows.
pub struct Keychain {
    service: String,
}
impl Keychain {
    pub fn new(service: &str) -> Self {
        Self { service: service.into() }
    }
}
impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Option<String> {
        keyring::Entry::new(&self.service, name).ok()?.get_password().ok()
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(&self.service, name)
            .and_then(|e| e.set_password(value))
            .map_err(|e| format!("trousseau inaccessible : {e}"))
    }
    fn delete(&self, name: &str) {
        if let Ok(e) = keyring::Entry::new(&self.service, name) {
            let _ = e.delete_credential();
        }
    }
}

/// Rangement en mémoire, pour les tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore(Mutex<std::collections::HashMap<String, String>>);
#[cfg(test)]
impl SecretStore for std::sync::Arc<MemoryStore> {
    fn get(&self, n: &str) -> Option<String> { (**self).get(n) }
    fn set(&self, n: &str, v: &str) -> Result<(), String> { (**self).set(n, v) }
    fn delete(&self, n: &str) { (**self).delete(n) }
}
#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().get(name).cloned()
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) {
        self.0.lock().unwrap().remove(name);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Device {
    license_id: String,
    device_id: String,
    device_secret: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Session {
    session_id: String,
    session_token: String,
    user: Value,
    heartbeat_seconds: u64,
    grace_minutes: u64,
    #[serde(default)]
    borrowed_until: Option<String>,
    #[serde(default)]
    offline_token: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Appels au serveur
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ApiError {
    /// 0 = serveur injoignable.
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
}

fn post(cfg: &Config, path: &str, body: Value, session: Option<&Session>) -> Result<ureq::Response, ApiError> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).build();
    let mut req = agent.post(&format!("{}{}", cfg.url.trim_end_matches('/'), path));
    if let Some(s) = session {
        req = req.set("X-Session-Id", &s.session_id).set("X-Session-Token", &s.session_token);
    }
    match req.send_json(body) {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(status, r)) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            Err(ApiError {
                status,
                code: v["code"].as_str().map(String::from),
                message: v["error"].as_str().or(v["detail"].as_str()).unwrap_or("Refus du serveur de licences").to_string(),
            })
        }
        Err(_) => Err(ApiError { status: 0, code: None, message: "Serveur de licences injoignable. Vérifiez la connexion Internet.".into() }),
    }
}

fn post_json(cfg: &Config, path: &str, body: Value, session: Option<&Session>) -> Result<Value, ApiError> {
    post(cfg, path, body, session)?
        .into_json()
        .map_err(|_| ApiError { status: 0, code: None, message: "Réponse illisible du serveur de licences".into() })
}

// ---------------------------------------------------------------------------------------------
// État de la licence sur ce poste
// ---------------------------------------------------------------------------------------------

struct Inner {
    device: Option<Device>,
    lease: Option<Value>,
    session: Option<Session>,
    /// Dernier signe de vie accepté par le serveur (horodatage Unix).
    last_ok: i64,
    /// Raison d'un verrouillage imposé par le serveur (session fermée par le maître, compte désactivé…).
    closed_reason: Option<String>,
    /// Le fil de signe de vie en cours ; changer cette valeur arrête l'ancien.
    heartbeat_generation: u64,
}

pub struct Licence {
    cfg: Config,
    store: Box<dyn SecretStore>,
    dir: PathBuf,
    inner: Mutex<Inner>,
}

const SECRET_DEVICE: &str = "poste";
const SECRET_SESSION: &str = "session";

fn random_secret(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).expect("générateur aléatoire indisponible");
    URL_SAFE_NO_PAD.encode(buf)
}

impl Licence {
    pub fn new(cfg: Config, store: Box<dyn SecretStore>, dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&dir);
        let device: Option<Device> = store.get(SECRET_DEVICE).and_then(|s| serde_json::from_str(&s).ok());
        let lease = std::fs::read_to_string(dir.join("licence.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
        let session: Option<Session> = store.get(SECRET_SESSION).and_then(|s| serde_json::from_str(&s).ok());
        let me = Arc::new(Self {
            cfg,
            store,
            dir,
            inner: Mutex::new(Inner { device, lease, session, last_ok: now(), closed_reason: None, heartbeat_generation: 0 }),
        });
        me
    }

    fn lease_claims(&self, inner: &Inner) -> Option<Value> {
        let d = inner.device.as_ref()?;
        let raw = inner.lease.as_ref()?["lease"].as_str()?;
        verify_token(raw, &self.cfg.public_key_pem, &self.cfg.product, &d.device_id, now())
    }

    fn save_lease(&self, inner: &mut Inner, lease: Value) -> Result<(), ApiError> {
        let d = inner.device.as_ref().ok_or_else(|| err("Poste non activé"))?;
        let raw = lease["lease"].as_str().unwrap_or("");
        if verify_token(raw, &self.cfg.public_key_pem, &self.cfg.product, &d.device_id, now()).is_none() {
            return Err(err("Autorisation reçue invalide : signature ou logiciel incorrect."));
        }
        let _ = std::fs::write(self.dir.join("licence.json"), lease.to_string());
        inner.lease = Some(lease);
        Ok(())
    }

    /// Au démarrage : actualise l'autorisation si possible et nettoie une session laissée ouverte
    /// par un arrêt brutal (sauf emprunt hors ligne, qui reste valable).
    pub fn startup(self: &Arc<Self>) {
        let (device, session) = {
            let i = self.inner.lock().unwrap();
            (i.device.clone(), i.session.clone())
        };
        if let Some(d) = &device {
            if let Ok(lease) = post_json(&self.cfg, "/api/v1/check", self.device_body(d), None) {
                let mut i = self.inner.lock().unwrap();
                let _ = self.save_lease(&mut i, lease);
            }
        }
        if let Some(s) = session {
            let borrowed = s.borrowed_until.is_some() && self.offline_claims(&s).is_some();
            if borrowed {
                self.start_heartbeat();
            } else {
                let _ = post(&self.cfg, "/api/v1/sessions/close", json!({"session_id": s.session_id, "session_token": s.session_token}), None);
                self.store.delete(SECRET_SESSION);
                self.inner.lock().unwrap().session = None;
            }
        }
    }

    fn device_body(&self, d: &Device) -> Value {
        json!({"license_id": d.license_id, "product_code": self.cfg.product, "device_id": d.device_id, "device_secret": d.device_secret})
    }

    fn offline_claims(&self, s: &Session) -> Option<Value> {
        let i = self.inner.lock().unwrap();
        let d = i.device.as_ref()?;
        let c = verify_token(s.offline_token.as_deref()?, &self.cfg.public_key_pem, &self.cfg.product, &d.device_id, now())?;
        (c["kind"] == "offline_loan" && c["session_id"] == s.session_id.as_str()).then_some(c)
    }

    /// Première activation du poste avec la clé de licence.
    pub fn activate(self: &Arc<Self>, key: &str, label: &str) -> Result<Value, ApiError> {
        let device = Device {
            license_id: String::new(),
            device_id: format!("poste-{}", random_secret(18)),
            device_secret: random_secret(36),
        };
        let resp = post_json(
            &self.cfg,
            "/api/v1/activate",
            json!({"product_code": self.cfg.product, "activation_code": key.trim(), "device_id": device.device_id,
                   "device_secret": device.device_secret, "device_label": label.chars().take(100).collect::<String>()}),
            None,
        )?;
        let device = Device { license_id: resp["license_id"].as_str().unwrap_or_default().to_string(), ..device };
        let mut i = self.inner.lock().unwrap();
        let previous = i.device.replace(device.clone());
        if let Err(e) = self.save_lease(&mut i, resp) {
            i.device = previous;
            return Err(e);
        }
        self.store.set(SECRET_DEVICE, &serde_json::to_string(&device).unwrap()).map_err(err)?;
        drop(i);
        Ok(self.state())
    }

    /// Connexion par e-mail et mot de passe. `force` reprend la session ouverte ailleurs.
    pub fn login(self: &Arc<Self>, email: &str, password: &str, force: bool) -> Result<Value, ApiError> {
        let d = self.inner.lock().unwrap().device.clone().ok_or_else(|| err("Ce poste n’est pas encore activé."))?;
        let r = post_json(
            &self.cfg,
            "/api/v1/sessions/login",
            json!({"license_id": d.license_id, "product_code": self.cfg.product, "device_id": d.device_id,
                   "device_secret": d.device_secret, "email": email.trim(), "password": password, "force": force}),
            None,
        )?;
        let s = Session {
            session_id: r["session_id"].as_str().unwrap_or_default().into(),
            session_token: r["session_token"].as_str().unwrap_or_default().into(),
            user: r["user"].clone(),
            heartbeat_seconds: r["heartbeat_seconds"].as_u64().unwrap_or(120).clamp(20, 300),
            grace_minutes: r["grace_minutes"].as_u64().unwrap_or(30).max(1),
            borrowed_until: None,
            offline_token: None,
        };
        self.store.set(SECRET_SESSION, &serde_json::to_string(&s).unwrap()).map_err(err)?;
        {
            let mut i = self.inner.lock().unwrap();
            i.session = Some(s);
            i.last_ok = now();
            i.closed_reason = None;
        }
        self.start_heartbeat();
        Ok(self.state())
    }

    /// Déconnexion : libère la place tout de suite (ou rend une place empruntée).
    pub fn logout(self: &Arc<Self>) -> Value {
        let s = {
            let mut i = self.inner.lock().unwrap();
            i.heartbeat_generation += 1;
            i.closed_reason = None;
            i.session.take()
        };
        if let Some(s) = s {
            let path = if s.borrowed_until.is_some() { "/api/v1/sessions/return" } else { "/api/v1/sessions/close" };
            let body = if s.borrowed_until.is_some() { json!({}) } else { json!({"session_id": s.session_id, "session_token": s.session_token}) };
            let _ = post(&self.cfg, path, body, Some(&s));
        }
        self.store.delete(SECRET_SESSION);
        self.state()
    }

    /// Emprunt de sa place pour travailler hors ligne pendant `days` jours.
    pub fn borrow(self: &Arc<Self>, days: u32) -> Result<Value, ApiError> {
        let s = self.inner.lock().unwrap().session.clone().ok_or_else(|| err("Connectez-vous d’abord."))?;
        let r = post_json(&self.cfg, "/api/v1/sessions/borrow", json!({"days": days}), Some(&s))?;
        let mut s2 = s.clone();
        s2.borrowed_until = r["borrowed_until"].as_str().map(String::from);
        s2.offline_token = r["offline_token"].as_str().map(String::from);
        if self.offline_claims(&s2).is_none() {
            return Err(err("Jeton hors ligne reçu invalide."));
        }
        self.store.set(SECRET_SESSION, &serde_json::to_string(&s2).unwrap()).map_err(err)?;
        let mut i = self.inner.lock().unwrap();
        i.session = Some(s2);
        i.last_ok = now();
        drop(i);
        Ok(json!({"state": self.state(), "message": r["message"]}))
    }

    /// Logo de l'entreprise (mis en cache, actualisé quand son empreinte change).
    pub fn logo(self: &Arc<Self>) -> Option<Value> {
        let (d, claims) = {
            let i = self.inner.lock().unwrap();
            (i.device.clone()?, self.lease_claims(&i)?)
        };
        let sha = claims["organization"]["logo_sha256"].as_str()?.to_string();
        let path = self.dir.join("logo.bin");
        let cached = std::fs::read(&path).ok().filter(|b| hex_sha(b) == sha);
        let bytes = match cached {
            Some(b) => b,
            None => {
                let r = post(&self.cfg, "/api/v1/organization/logo",
                             json!({"license_id": d.license_id, "device_id": d.device_id, "device_secret": d.device_secret}), None).ok()?;
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut r.into_reader().take(2 * 1024 * 1024), &mut b).ok()?;
                if hex_sha(&b) != sha {
                    return None;
                }
                let _ = std::fs::write(&path, &b);
                b
            }
        };
        let mime = if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        Some(json!({"mime": mime, "base64": STANDARD.encode(bytes)}))
    }

    /// Signe de vie régulier : garde la place réservée et détecte une session fermée à distance.
    fn start_heartbeat(self: &Arc<Self>) {
        let generation = {
            let mut i = self.inner.lock().unwrap();
            i.heartbeat_generation += 1;
            i.heartbeat_generation
        };
        let me = Arc::clone(self);
        std::thread::spawn(move || loop {
            let s = {
                let i = me.inner.lock().unwrap();
                if i.heartbeat_generation != generation {
                    return;
                }
                match &i.session {
                    Some(s) => s.clone(),
                    None => return,
                }
            };
            match post(&me.cfg, "/api/v1/sessions/heartbeat", json!({"session_id": s.session_id, "session_token": s.session_token}), None) {
                Ok(_) => me.inner.lock().unwrap().last_ok = now(),
                Err(e) if e.status == 0 => {} // coupure : la tolérance s'applique
                Err(e) => {
                    // Session refusée par le serveur (fermée par le maître, compte désactivé, expirée…).
                    let mut i = me.inner.lock().unwrap();
                    if i.heartbeat_generation == generation {
                        i.closed_reason = Some(e.message);
                        i.session = None;
                        me.store.delete(SECRET_SESSION);
                    }
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(s.heartbeat_seconds.min(60)));
        });
    }

    /// Ce que la page doit afficher. Jamais de secret.
    pub fn state(&self) -> Value {
        let i = self.inner.lock().unwrap();
        let claims = self.lease_claims(&i);
        let organization = claims.as_ref().map(|c| c["organization"].clone()).unwrap_or(Value::Null);
        let base = json!({"version": 1, "server": self.cfg.url});
        let mut out = base;
        if i.device.is_none() {
            out["etat"] = json!("non_active");
            return out;
        }
        if claims.is_none() {
            out["etat"] = json!("autorisation_expiree");
            out["message"] = json!("L’autorisation de ce poste doit être actualisée : connectez-le à Internet puis relancez SCHÉMALIO.");
            return out;
        }
        out["organisation"] = organization;
        out["modules"] = claims.as_ref().map(|c| c["modules"].clone()).unwrap_or(Value::Null);
        match &i.session {
            None => {
                out["etat"] = json!("deconnecte");
                if let Some(r) = &i.closed_reason {
                    out["message"] = json!(format!("Session fermée : {r}"));
                }
            }
            Some(s) => {
                out["utilisateur"] = s.user.clone();
                if let Some(until) = &s.borrowed_until {
                    out["etat"] = json!("emprunt");
                    out["emprunt_jusqu_au"] = json!(until);
                } else {
                    let silent = now() - i.last_ok;
                    let grace = (s.grace_minutes * 60) as i64;
                    // Le signe de vie part au moins toutes les 60 s : deux absences de réponse = coupure.
                    if silent <= (s.heartbeat_seconds.min(60) as i64) * 2 + 15 {
                        out["etat"] = json!("connecte");
                    } else if silent < grace {
                        out["etat"] = json!("coupure");
                        out["secondes_restantes"] = json!(grace - silent);
                    } else {
                        out["etat"] = json!("verrouille");
                        out["message"] = json!("Connexion au serveur de licences perdue depuis plus de "
                            .to_string() + &s.grace_minutes.to_string() + " minutes. Votre travail est conservé : reconnectez-vous.");
                    }
                }
            }
        }
        out
    }

    /// Verrouillage dépassé : on oublie la session locale (le serveur l'a déjà libérée).
    pub fn drop_expired_session(&self) {
        let mut i = self.inner.lock().unwrap();
        i.heartbeat_generation += 1;
        i.session = None;
        self.store.delete(SECRET_SESSION);
    }

    #[cfg(test)]
    fn set_last_ok(&self, t: i64) {
        // Simule une coupure : le signe de vie est arrêté pour que l'horloge ne soit pas rafraîchie.
        let mut i = self.inner.lock().unwrap();
        i.heartbeat_generation += 1;
        i.last_ok = t;
    }
}

fn err(m: impl Into<String>) -> ApiError {
    ApiError { status: 0, code: None, message: m.into() }
}

fn hex_sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

use std::io::Read as _;

#[cfg(test)]
mod tests {
    use super::*;

    /// Test de bout en bout contre un vrai serveur de licences (lancé par scripts/test-licence.sh).
    /// Variables : KORXIA_TEST_URL, KORXIA_TEST_PEM, KORXIA_TEST_PRODUCT, KORXIA_TEST_KEY,
    /// KORXIA_TEST_EMAIL, KORXIA_TEST_PASSWORD, KORXIA_TEST_EMAIL2.
    #[test]
    #[ignore]
    fn bout_en_bout() {
        let v = |k: &str| std::env::var(k).unwrap();
        let cfg = Config { url: v("KORXIA_TEST_URL"), product: v("KORXIA_TEST_PRODUCT"), public_key_pem: v("KORXIA_TEST_PEM") };
        let dir = std::env::temp_dir().join(format!("schemalio-test-{}", random_secret(6)));
        let store = Arc::new(MemoryStore::default());
        let lic = Licence::new(cfg.clone(), Box::new(Arc::clone(&store)), dir.clone());
        assert_eq!(lic.state()["etat"], "non_active");

        // Mauvaise clé : refus propre.
        let bad = lic.activate("SCH-AAAAA-BBBBB-CCCCC-DDDDD", "Poste test").unwrap_err();
        assert!(bad.status >= 400, "{bad:?}");

        // Activation (clé saisie en minuscules avec espaces : tolérée).
        let key = v("KORXIA_TEST_KEY").to_lowercase().replace('-', " ");
        let st = lic.activate(&key, "Poste test").unwrap();
        assert_eq!(st["etat"], "deconnecte", "{st}");
        assert!(st["organisation"]["name"].as_str().unwrap().len() > 1);

        // Mauvais mot de passe.
        let e = lic.login(&v("KORXIA_TEST_EMAIL"), "faux-mot-de-passe", false).unwrap_err();
        assert_eq!(e.status, 403);

        // Connexion.
        let st = lic.login(&v("KORXIA_TEST_EMAIL"), &v("KORXIA_TEST_PASSWORD"), false).unwrap();
        assert_eq!(st["etat"], "connecte", "{st}");
        assert_eq!(st["utilisateur"]["email"], v("KORXIA_TEST_EMAIL"));
        assert!(st.to_string().find("session_token").is_none(), "aucun secret vers la page");

        // Un second poste avec le même compte : code session_elsewhere, puis reprise.
        let lic2 = Licence::new(cfg.clone(), Box::new(MemoryStore::default()), dir.join("b"));
        lic2.activate(&v("KORXIA_TEST_KEY"), "Poste 2").unwrap();
        let e = lic2.login(&v("KORXIA_TEST_EMAIL"), &v("KORXIA_TEST_PASSWORD"), false).unwrap_err();
        assert_eq!(e.code.as_deref(), Some("session_elsewhere"), "{e:?}");
        assert_eq!(lic2.login(&v("KORXIA_TEST_EMAIL"), &v("KORXIA_TEST_PASSWORD"), true).unwrap()["etat"], "connecte");
        // Le premier poste découvre au signe de vie suivant que sa session a été reprise.
        lic.start_heartbeat();
        std::thread::sleep(Duration::from_millis(1500));
        let st = lic.state();
        assert_eq!(st["etat"], "deconnecte", "{st}");
        assert!(st["message"].as_str().unwrap_or("").contains("Session fermée"));

        // Licence à 1 place : le second compte trouve tout occupé.
        let e = lic.login(&v("KORXIA_TEST_EMAIL2"), &v("KORXIA_TEST_PASSWORD"), false).unwrap_err();
        assert_eq!(e.code.as_deref(), Some("seats_full"), "{e:?}");

        // Déconnexion du poste 2 : la place se libère pour le second compte.
        assert_eq!(lic2.logout()["etat"], "deconnecte");
        assert_eq!(lic.login(&v("KORXIA_TEST_EMAIL2"), &v("KORXIA_TEST_PASSWORD"), false).unwrap()["etat"], "connecte");

        // Coupure : tolérance puis verrouillage.
        lic.set_last_ok(now() - 600);
        assert_eq!(lic.state()["etat"], "coupure");
        lic.set_last_ok(now() - 3600);
        assert_eq!(lic.state()["etat"], "verrouille");
        lic.set_last_ok(now());

        // Emprunt hors ligne, survit à un redémarrage (même trousseau).
        let r = lic.borrow(3).unwrap();
        assert_eq!(r["state"]["etat"], "emprunt", "{r}");
        // Redémarrage sans réseau : serveur injoignable, l'emprunt et l'autorisation restent valables.
        let offline = Config { url: "http://127.0.0.1:9".into(), ..cfg.clone() };
        let restarted = Licence::new(offline, Box::new(Arc::clone(&store)), dir.clone());
        restarted.startup();
        let st = restarted.state();
        assert_eq!(st["etat"], "emprunt", "{st}");
        assert_eq!(st["utilisateur"]["email"], v("KORXIA_TEST_EMAIL2"));

        // Logo de l'entreprise.
        let logo = lic.logo().expect("logo");
        assert_eq!(logo["mime"], "image/png");

        // Restitution.
        assert_eq!(lic.logout()["etat"], "deconnecte");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn jeton_falsifie_refuse() {
        let pem = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAGb9ECWmEzf6FQbrBZ9w7lshQhqowtrbLDFw4rXAxZuE=\n-----END PUBLIC KEY-----\n";
        assert!(verify_token("a.b.c", pem, "SCHEMALIO", "x", now()).is_none());
        assert!(verify_token("", pem, "SCHEMALIO", "x", now()).is_none());
    }
}
