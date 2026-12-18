//! SCHÉMALIO — application de bureau (KORXIA Solutions).
//! S1 : fenêtre, pont JavaScript et « Enregistrer sous ». S2 : licence KORXIA (module `licence`).

mod licence;

use licence::{ApiError, Licence};
use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::sync::Arc;
use tauri::{ipc::InvokeBody, AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

/// Script injecté avant le chargement de SCHÉMALIO (voir desktop/bridge.js).
const BRIDGE: &str = include_str!("../../desktop/bridge.js");

/// Taille maximale d'un fichier enregistré (un ZIP de tous les schémas reste bien en dessous).
const MAX_SAVE_BYTES: usize = 512 * 1024 * 1024;

/// Ouvre la fenêtre « Enregistrer sous » et écrit le fichier reçu de la page.
/// Le contenu arrive en binaire brut ; le nom proposé arrive dans l'en-tête `x-file-name`.
/// Renvoie le chemin choisi, ou rien si l'utilisateur a annulé.
#[tauri::command]
async fn save_file(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<Option<String>, String> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("contenu attendu en binaire".into());
    };
    if data.is_empty() || data.len() > MAX_SAVE_BYTES {
        return Err("fichier vide ou trop volumineux".into());
    }
    let suggested = request
        .headers()
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .map(|v| percent_decode_str(v).decode_utf8_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    let suggested = safe_file_name(&suggested);

    let mut dialog = app.dialog().file().set_file_name(&suggested);
    if let Some(ext) = suggested.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        let label = match ext.as_str() {
            "pdf" => "Document PDF",
            "zip" => "Archive ZIP",
            "json" => "Fichier JSON",
            _ => "Fichier",
        };
        dialog = dialog.add_filter(label, &[ext.as_str()]);
    }
    let Some(target) = dialog.blocking_save_file() else {
        return Ok(None);
    };
    let path = target.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, data).map_err(|e| format!("écriture impossible : {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Garde un nom de fichier simple : pas de dossier, pas de caractère interdit sous Windows.
fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() { "document".into() } else { cleaned.chars().take(180).collect() }
}

// --- Licence : commandes appelées par la page (aucun secret n'en sort) ------------------------

type Lic<'a> = State<'a, Arc<Licence>>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tauri::async_runtime::spawn_blocking(f).await.expect("tâche interrompue")
}

#[tauri::command]
fn licence_etat(lic: Lic<'_>) -> Value {
    lic.state()
}

#[tauri::command]
async fn licence_activer(lic: Lic<'_>, cle: String) -> Result<Value, ApiError> {
    let lic = Arc::clone(&lic);
    let label = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| format!("Poste {}", if cfg!(target_os = "macos") { "Mac" } else { "Windows" }));
    blocking(move || lic.activate(&cle, &label)).await
}

#[tauri::command]
async fn licence_connecter(lic: Lic<'_>, email: String, mot_de_passe: String, forcer: bool) -> Result<Value, ApiError> {
    let lic = Arc::clone(&lic);
    blocking(move || lic.login(&email, &mot_de_passe, forcer)).await
}

#[tauri::command]
async fn licence_deconnecter(lic: Lic<'_>) -> Result<Value, ApiError> {
    let lic = Arc::clone(&lic);
    Ok(blocking(move || lic.logout()).await)
}

#[tauri::command]
async fn licence_emprunter(lic: Lic<'_>, jours: u32) -> Result<Value, ApiError> {
    let lic = Arc::clone(&lic);
    blocking(move || lic.borrow(jours)).await
}

#[tauri::command]
async fn licence_logo(lic: Lic<'_>) -> Result<Option<Value>, ApiError> {
    let lic = Arc::clone(&lic);
    Ok(blocking(move || lic.logo()).await)
}

#[tauri::command]
fn licence_oublier_session(lic: Lic<'_>) -> Value {
    lic.drop_expired_session();
    lic.state()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            save_file,
            licence_etat,
            licence_activer,
            licence_connecter,
            licence_deconnecter,
            licence_emprunter,
            licence_logo,
            licence_oublier_session
        ])
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let lic = Licence::new(licence::embedded_config(), Box::new(licence::Keychain::new("fr.korxia-solutions.schemalio")), dir);
            // Actualisation de l'autorisation en arrière-plan : la fenêtre s'ouvre sans attendre le réseau.
            let starting = Arc::clone(&lic);
            std::thread::spawn(move || starting.startup());
            app.manage(lic);
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("SCHÉMALIO")
                .inner_size(1440.0, 920.0)
                .min_inner_size(1024.0, 680.0)
                .center()
                // Le glisser-déposer de fichiers (Excel, PDF) doit arriver à SCHÉMALIO, pas à l'application.
                .disable_drag_drop_handler()
                .initialization_script(BRIDGE)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("erreur au démarrage de SCHÉMALIO");
}

#[cfg(test)]
mod tests {
    use super::safe_file_name;

    #[test]
    fn noms_de_fichiers_nettoyes() {
        assert_eq!(safe_file_name("Schéma TGBT.pdf"), "Schéma TGBT.pdf");
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\a\\b:c?.pdf"), "b_c_.pdf");
        assert_eq!(safe_file_name("..."), "document");
        assert_eq!(safe_file_name(""), "document");
    }
}
