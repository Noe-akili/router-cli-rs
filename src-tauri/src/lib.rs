//! Application Tauri dlinkctl.
//!
//! Le contrôleur (axum) tourne dans un thread Tokio embarqué et écoute
//! uniquement sur `127.0.0.1` (port éphémère). L'interface web intégrée parle
//! à l'API via des commandes Tauri (`api_proxy`, `upload_proxy`), ce qui évite
//! les problèmes de CORS / cleartext sur Android comme sur Ubuntu.

use std::net::TcpListener as StdListener;
use std::time::Duration;

use dlinkctl::controller::{api, Config};
use serde::Serialize;
use tauri::{Manager, State};

struct AppState {
    port: u16,
}

#[derive(Serialize)]
struct ApiReply {
    status: u16,
    body: serde_json::Value,
}

fn check_path(path: &str) -> Result<(), String> {
    if !path.starts_with("/api/") || path.starts_with("//") || path.contains("://") {
        return Err("chemin d'API invalide".to_string());
    }
    Ok(())
}

fn parse_reply(status: u16, text: String) -> ApiReply {
    let body = serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({ "raw": text }));
    ApiReply { status, body }
}

fn forward(
    port: u16,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<ApiReply, String> {
    check_path(path)?;
    let url = format!("http://127.0.0.1:{port}{path}");
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .build();
    let method = method.to_uppercase();
    let req = match method.as_str() {
        "GET" => agent.get(&url),
        "POST" => agent.post(&url),
        "PUT" => agent.put(&url),
        "DELETE" => agent.delete(&url),
        other => return Err(format!("méthode non supportée : {other}")),
    };
    let res = match body {
        Some(v) => req.set("Content-Type", "application/json").send_json(v),
        None if method == "POST" || method == "PUT" => req
            .set("Content-Type", "application/json")
            .send_string("{}"),
        None => req.call(),
    };
    match res {
        Ok(r) => {
            let status = r.status();
            let text = r.into_string().map_err(|e| e.to_string())?;
            Ok(parse_reply(status, text))
        }
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            Ok(parse_reply(code, text))
        }
        Err(ureq::Error::Transport(t)) => Err(format!("contrôleur injoignable : {t}")),
    }
}

#[tauri::command]
async fn api_proxy(
    state: State<'_, AppState>,
    method: String,
    path: String,
    body: Option<serde_json::Value>,
) -> Result<ApiReply, String> {
    let port = state.port;
    tauri::async_runtime::spawn_blocking(move || forward(port, &method, &path, body))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn upload_proxy(
    state: State<'_, AppState>,
    path: String,
    filename: String,
    data: Vec<u8>,
) -> Result<ApiReply, String> {
    let port = state.port;
    tauri::async_runtime::spawn_blocking(move || {
        check_path(&path)?;
        let url = format!("http://127.0.0.1:{port}{path}");
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(180))
            .build();
        let res = agent
            .post(&url)
            .set("Content-Type", "application/octet-stream")
            .set("x-filename", &filename)
            .send_bytes(&data);
        match res {
            Ok(r) => {
                let status = r.status();
                let text = r.into_string().map_err(|e| e.to_string())?;
                Ok(parse_reply(status, text))
            }
            Err(ureq::Error::Status(code, r)) => {
                let text = r.into_string().unwrap_or_default();
                Ok(parse_reply(code, text))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("contrôleur injoignable : {t}")),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn start_controller<R: tauri::Runtime>(app: &tauri::App<R>) -> Result<u16, Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;

    let listener = StdListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();

    let cfg = Config {
        host: dlinkctl::DEFAULT_HOST.to_string(),
        user: dlinkctl::DEFAULT_USER.to_string(),
        password: String::new(),
        // L'application démarre sur le profil de démo (aucun routeur requis) :
        // l'utilisateur ajoute ses routeurs réels dans la page « Routeurs ».
        demo: true,
        // Dans l'application, le flag maître est actif ; le verrou par profil
        // (`allow_write`) reste disponible pour les profils en lecture seule.
        allow_write: true,
        data_dir: data_dir.clone(),
        web_dir: data_dir.join("web"),
        bind: format!("127.0.0.1:{port}"),
    };

    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("runtime tokio : {e}");
                return;
            }
        };
        rt.block_on(async move {
            match tokio::net::TcpListener::from_std(listener) {
                Ok(l) => {
                    if let Err(e) = api::serve_listener(cfg, l).await {
                        eprintln!("contrôleur arrêté : {e}");
                    }
                }
                Err(e) => eprintln!("listener tokio : {e}"),
            }
        });
    });

    Ok(port)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let port = start_controller(app)?;
            app.manage(AppState { port });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![api_proxy, upload_proxy])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de dlinkctl");
}
