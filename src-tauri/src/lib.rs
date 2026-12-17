//! SCHÉMALIO — application de bureau (KORXIA Solutions).
//! Étape S1 : fenêtre, pont JavaScript et « Enregistrer sous ». La licence arrive à l'étape S2.

use percent_encoding::percent_decode_str;
use tauri::{ipc::InvokeBody, AppHandle, WebviewUrl, WebviewWindowBuilder};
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![save_file])
        .setup(|app| {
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
