//! Backend web : expose les données du routeur en JSON et sert l'interface moderne.
//!
//! Toutes les requêtes routeur sont sérialisées (le firmware n'accepte qu'une
//! session admin à la fois) et mises en cache 5 s.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router as AxumRouter,
};
use clap::Parser;
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};

use dlinkctl::{
    decode_passwd, human_duration, mask, s, snum, Router as Dlink, DEFAULT_HOST, DEFAULT_USER,
};

// Données de démo embarquées (assainies).
const DEMO_INFO: &str = include_str!("../../demo/info.json");
const DEMO_WIFI: &str = include_str!("../../demo/wifi.json");
const DEMO_CLIENTS: &str = include_str!("../../demo/clients.json");
const DEMO_LAN: &str = include_str!("../../demo/lan.json");
const DEMO_APN: &str = include_str!("../../demo/apn.json");
const DEMO_STATUS: &str = include_str!("../../demo/status.json");
const DEMO_FIREWALL: &str = include_str!("../../demo/firewall.json");
const DEMO_ACCOUNT: &str = include_str!("../../demo/account.json");

const COMMON_PASSWORDS: &[&str] = &[
    "123456",
    "12345678",
    "123456789",
    "password",
    "admin",
    "admin123",
    "root",
    "azerty",
    "motdepasse",
    "00000000",
    "11111111",
];

// ---------------------------------------------------------------------------
// État
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct App {
    inner: Arc<Inner>,
}

struct Inner {
    host: String,
    user: String,
    password: String,
    demo: bool,
    state: Mutex<Cache>,
}

struct Cache {
    router: Option<Dlink>,
    cache: HashMap<String, (Instant, Value)>,
}

impl Inner {
    fn get(&self, key: &str, query: &str) -> Result<Value> {
        if self.demo {
            return demo_raw(key).ok_or_else(|| anyhow!("donnée de démo absente : {key}"));
        }

        let mut st = self
            .state
            .lock()
            .map_err(|_| anyhow!("verrou empoisonné"))?;

        if let Some((t, v)) = st.cache.get(key) {
            if t.elapsed() < Duration::from_secs(5) {
                return Ok(v.clone());
            }
        }

        if st
            .router
            .as_ref()
            .map(|r| r.needs_relogin())
            .unwrap_or(true)
        {
            let mut r = Dlink::new(&self.host, &self.user, &self.password);
            r.login()?;
            st.router = Some(r);
        }

        let first = st.router.as_ref().unwrap().get(query);
        let value = match first {
            Ok(v) => v,
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("401") || msg.contains("session") {
                    let mut r = Dlink::new(&self.host, &self.user, &self.password);
                    r.login()?;
                    let v = r.get(query)?;
                    st.router = Some(r);
                    v
                } else {
                    return Err(e);
                }
            }
        };

        st.cache
            .insert(key.to_string(), (Instant::now(), value.clone()));
        Ok(value)
    }

    fn logout(&self) {
        if let Ok(mut st) = self.state.lock() {
            if let Some(mut r) = st.router.take() {
                r.logout();
            }
            st.cache.clear();
        }
    }
}

fn demo_raw(key: &str) -> Option<Value> {
    let raw = match key {
        "info" => DEMO_INFO,
        "wifi" => DEMO_WIFI,
        "clients" => DEMO_CLIENTS,
        "lan" => DEMO_LAN,
        "apn" => DEMO_APN,
        "status" => DEMO_STATUS,
        "firewall" => DEMO_FIREWALL,
        "account" => DEMO_ACCOUNT,
        _ => return None,
    };
    serde_json::from_str(raw).ok()
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn meta(inner: &Inner) -> Value {
    let mode = if inner.demo { "demo" } else { "live" };
    json!({
        "mode": mode,
        "host": inner.host.clone(),
        "generated_at": now_epoch(),
    })
}

// ---------------------------------------------------------------------------
// Normalisation des données pour le front
// ---------------------------------------------------------------------------

fn normalize_info(v: &Value, reveal: bool) -> Value {
    let id = |x: &str| if reveal { x.to_string() } else { mask(x, 4) };
    json!({
        "model": s(v, "/model_name"),
        "firmware": s(v, "/fw_ver"),
        "revision": s(v, "/revision_number"),
        "modem": s(v, "/modem_ver"),
        "hardware": s(v, "/hw_ver"),
        "mac_lan": s(v, "/lan_mac"),
        "imei": id(s(v, "/imei")),
        "imsi": id(s(v, "/imsi")),
        "number": s(v, "/my_number"),
        "serial": s(v, "/fullsn"),
    })
}

fn normalize_wifi(v: &Value, reveal: bool) -> Value {
    let clear = decode_passwd(s(v, "/wifi/AP1/wpa_passphrase"));
    let mut obj = json!({
        "ssid": s(v, "/wifi/AP1/ssid"),
        "enabled": snum(v, "/wifi/AP1/enable") == "1",
        "channel": snum(v, "/wifi/AP1/channel"),
        "hidden": snum(v, "/wifi/AP1/hidden") == "1",
        "security_code": snum(v, "/wifi/AP1/security"),
        "wpa_auth_code": snum(v, "/wifi/AP1/wpa_auth"),
        "password_masked": "*".repeat(clear.chars().count()),
        "wps_enabled": snum(v, "/wifi/WPS/enable") == "1",
        "wps_pin": snum(v, "/wifi/WPS/enrollee_pin"),
        "max_sta": snum(v, "/wifi/AP1/max_sta"),
        "ap_mode": snum(v, "/wifi/WiFi/ap_mode"),
    });
    if reveal {
        obj["password"] = json!(clear);
    }
    obj
}

fn normalize_clients(v: &Value) -> Value {
    let mut items = Vec::new();
    if let Some(list) = v.get("clilist").and_then(Value::as_array) {
        for c in list {
            let mac = s(c, "/mac");
            if mac.is_empty() || mac == "-" {
                continue;
            }
            items.push(json!({
                "name": s(c, "/hname"),
                "ip": s(c, "/ip"),
                "mac": mac,
                "connected_seconds": snum(c, "/conntm").parse::<i64>().unwrap_or(0),
                "connected_human": human_duration(&snum(c, "/conntm")),
                "lease_minutes": snum(c, "/leasetm"),
            }));
        }
    }
    let count = v
        .get("client_num")
        .and_then(Value::as_str)
        .and_then(|x| x.parse::<usize>().ok())
        .unwrap_or(items.len());
    json!({ "count": count, "items": items })
}

fn normalize_lan(v: &Value) -> Value {
    json!({
        "ip": s(v, "/lan/LAN/ip4_addr"),
        "mask": snum(v, "/lan/LAN/ip4_subnet_mask"),
        "dhcp_enabled": snum(v, "/lan/DHCP4S/enable") == "1",
        "start_ip": s(v, "/lan/DHCP4S/start_ip"),
        "pool_size": snum(v, "/lan/DHCP4S/num"),
        "lease_seconds": snum(v, "/lan/DHCP4S/inflease"),
        "lease_human": human_duration(&snum(v, "/lan/DHCP4S/inflease")),
    })
}

fn normalize_status(v: &Value) -> Value {
    json!({
        "wifi_sta": snum(v, "/WiFi_STA"),
        "quota_enabled": snum(v, "/NWSTAT/enable") == "1",
        "quota_limit_mb": snum(v, "/NWSTAT/quota_limit"),
        "block_onlimit": snum(v, "/NWSTAT/block_onlimit"),
        "sim_type": snum(v, "/NWSTAT/bm_sim_type"),
        "data_total_mb": snum(v, "/NWSTAT/bm_data_total"),
    })
}

fn normalize_firewall(v: &Value) -> Value {
    json!({
        "enabled": snum(v, "/Firewall/enable") == "1",
        "dmz_enabled": snum(v, "/DMZ/enable") == "1",
        "dmz_ip": s(v, "/DMZ/ip"),
        "wan_v4": snum(v, "/WAN_ACCESS/v4_allow"),
        "wan_v6": snum(v, "/WAN_ACCESS/v6_allow"),
        "admin_port": snum(v, "/WAN_ACCESS/port"),
        "upnp_code": snum(v, "/Upnp/enable"),
        "nat_type": snum(v, "/bm_natType"),
    })
}

fn normalize_apn(v: &Value) -> Value {
    let mut profiles = Vec::new();
    if let Some(apn) = v.get("apn").and_then(Value::as_object) {
        let mut keys: Vec<&String> = apn.keys().filter(|k| k.starts_with("APN_")).collect();
        keys.sort();
        for k in keys {
            let c = &apn[k];
            profiles.push(json!({
                "name": k,
                "apn": s(c, "/apn"),
                "username": s(c, "/uname"),
                "auth": snum(c, "/auth"),
                "type": snum(c, "/type"),
                "pdp_type": snum(c, "/pdp_type"),
            }));
        }
    }
    json!({ "profiles": profiles })
}

// ---------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------

fn build_audit(inner: &Inner, info: &Value, wifi: &Value, firewall: &Value) -> Value {
    let mut findings: Vec<Value> = Vec::new();
    let mut add = |sev: &str, title: &str, detail: String, advice: &str| {
        findings.push(json!({
            "severity": sev,
            "title": title,
            "detail": detail,
            "advice": advice,
        }));
    };

    add(
        "moyen",
        "Interface d'admin en HTTP (non chiffré)",
        "Identifiants et cookies circulent en clair : un attaquant sur le même \
         Wi-Fi peut les intercepter."
            .into(),
        "Active HTTPS si le firmware le propose ; sinon évite l'admin sur un \
         réseau non maîtrisé.",
    );

    let clear = if inner.demo {
        demo_raw("account")
            .map(|a| decode_passwd(s(&a, "/DEVICE/web_passwd")))
            .unwrap_or_default()
    } else {
        inner.password.clone()
    };
    let weak = clear.chars().count() < 10
        || clear.chars().all(|c| c.is_ascii_digit())
        || COMMON_PASSWORDS.contains(&clear.to_lowercase().as_str());
    if weak {
        add(
            "eleve",
            "Mot de passe administrateur faible",
            format!(
                "Longueur {}, {}. Un mot de passe court ou numérique se devine \
                 ou se force facilement.",
                clear.chars().count(),
                if clear.chars().all(|c| c.is_ascii_digit()) {
                    "chiffres uniquement"
                } else {
                    "mot courant"
                }
            ),
            "Choisis une phrase de passe d'au moins 12 caractères, unique.",
        );
    }

    if s(wifi, "/wifi/WPS/enable") == "1" {
        add(
            "eleve",
            "WPS activé",
            "Le PIN WPS est vulnérable au brute force et au Pixie Dust.".into(),
            "Désactive WPS dans l'interface Wi-Fi si tu ne l'utilises pas.",
        );
    }

    let modem = s(info, "/modem_ver");
    if let Some(date) = modem.rsplit('_').next().filter(|d| d.len() == 6) {
        if let Ok(y) = date[0..2].parse::<i32>() {
            let year = 2000 + y;
            if year <= 2023 {
                add(
                    "moyen",
                    "Firmware ancien",
                    format!("Daté de {year} ({modem}) : des CVE publiques existent souvent."),
                    "Vérifie les mises à jour sur le site D-Link de ton modèle.",
                );
            }
        }
    }

    let v4 = s(firewall, "/WAN_ACCESS/v4_allow");
    if !matches!(v4, "0" | "" | "-") {
        add(
            "critique",
            "Administration accessible depuis Internet",
            "L'interface d'admin répond sur le WAN.".into(),
            "Désactive immédiatement l'accès distant (WAN access).",
        );
    }

    if s(firewall, "/DMZ/enable") == "1" {
        add(
            "eleve",
            "DMZ activée",
            "Un hôte est exposé sans filtrage.".into(),
            "Désactive la DMZ sauf besoin précis.",
        );
    }

    if s(firewall, "/Upnp/enable") == "2" {
        add(
            "info",
            "UPnP peut-être activé (code 2)",
            "UPnP permet aux applications d'ouvrir des ports seules.".into(),
            "Désactive UPnP si tu ne l'utilises pas.",
        );
    }

    let mut score: i32 = 100;
    let mut counts = [0i32; 4];
    for f in &findings {
        let sev = f["severity"].as_str().unwrap_or("info");
        let (idx, pen) = match sev {
            "critique" => (0, 30),
            "eleve" => (1, 15),
            "moyen" => (2, 7),
            _ => (3, 2),
        };
        counts[idx] += 1;
        score -= pen;
    }
    let score = score.clamp(0, 100);
    let grade = if score >= 90 {
        "A"
    } else if score >= 75 {
        "B"
    } else if score >= 60 {
        "C"
    } else if score >= 40 {
        "D"
    } else {
        "E"
    };

    json!({
        "score": score,
        "grade": grade,
        "findings": findings,
        "counts": {
            "critique": counts[0],
            "eleve": counts[1],
            "moyen": counts[2],
            "info": counts[3],
        },
    })
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

fn api_error(code: StatusCode, e: anyhow::Error) -> Response {
    (code, Json(json!({ "error": e.to_string() }))).into_response()
}

fn respond(res: std::result::Result<Result<Value>, tokio::task::JoinError>) -> Response {
    match res {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => api_error(StatusCode::BAD_GATEWAY, e),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, anyhow!(e)),
    }
}

async fn api_health(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let host = inner.host.clone();
    if inner.demo {
        return Json(json!({ "status": "ok", "mode": "demo", "host": host })).into_response();
    }
    let res = tokio::task::spawn_blocking(move || inner.get("info", "DynUpdate=about_sys")).await;
    match res {
        Ok(Ok(_)) => Json(json!({ "status": "ok", "mode": "live", "host": host })).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_GATEWAY,
            Json(
                json!({ "status": "error", "mode": "live", "host": host, "error": e.to_string() }),
            ),
        )
            .into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, anyhow!(e)),
    }
}

async fn api_overview(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let info = inner.get("info", "DynUpdate=about_sys")?;
        let wifi = inner.get("wifi", "CfgType=get_wifi_cfg")?;
        let clients = inner.get("clients", "CfgType=get_client_list")?;
        let lan = inner.get("lan", "CfgType=get_cfg&filetype=lan")?;
        let status = inner.get("status", "FileID=16&sect_name=NWSTAT")?;
        let firewall = inner.get("firewall", "FileID=3")?;
        let apn = inner.get("apn", "CfgType=get_apn_cfg")?;
        let audit = build_audit(&inner, &info, &wifi, &firewall);

        Ok(json!({
            "meta": meta(&inner),
            "info": normalize_info(&info, false),
            "wifi": normalize_wifi(&wifi, false),
            "clients": normalize_clients(&clients),
            "lan": normalize_lan(&lan),
            "status": normalize_status(&status),
            "firewall": normalize_firewall(&firewall),
            "apn": normalize_apn(&apn),
            "audit": {
                "score": audit["score"],
                "grade": audit["grade"],
                "counts": audit["counts"],
            },
        }))
    })
    .await;
    respond(res)
}

async fn api_audit(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let info = inner.get("info", "DynUpdate=about_sys")?;
        let wifi = inner.get("wifi", "CfgType=get_wifi_cfg")?;
        let firewall = inner.get("firewall", "FileID=3")?;
        let audit = build_audit(&inner, &info, &wifi, &firewall);
        Ok(json!({ "meta": meta(&inner), "audit": audit }))
    })
    .await;
    respond(res)
}

#[derive(Deserialize)]
struct RevealQuery {
    #[serde(default)]
    reveal: Option<u8>,
}

async fn api_wifi(State(app): State<App>, Query(q): Query<RevealQuery>) -> Response {
    let reveal = q.reveal.unwrap_or(0) == 1;
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("wifi", "CfgType=get_wifi_cfg")?;
        Ok(json!({ "meta": meta(&inner), "wifi": normalize_wifi(&v, reveal) }))
    })
    .await;
    respond(res)
}

async fn api_info(State(app): State<App>, Query(q): Query<RevealQuery>) -> Response {
    let reveal = q.reveal.unwrap_or(0) == 1;
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("info", "DynUpdate=about_sys")?;
        Ok(json!({ "meta": meta(&inner), "info": normalize_info(&v, reveal) }))
    })
    .await;
    respond(res)
}

async fn api_clients(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("clients", "CfgType=get_client_list")?;
        Ok(json!({ "meta": meta(&inner), "clients": normalize_clients(&v) }))
    })
    .await;
    respond(res)
}

async fn api_lan(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("lan", "CfgType=get_cfg&filetype=lan")?;
        Ok(json!({ "meta": meta(&inner), "lan": normalize_lan(&v) }))
    })
    .await;
    respond(res)
}

async fn api_apn(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("apn", "CfgType=get_apn_cfg")?;
        Ok(json!({ "meta": meta(&inner), "apn": normalize_apn(&v) }))
    })
    .await;
    respond(res)
}

async fn api_status(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("status", "FileID=16&sect_name=NWSTAT")?;
        Ok(json!({ "meta": meta(&inner), "status": normalize_status(&v) }))
    })
    .await;
    respond(res)
}

async fn api_firewall(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value> {
        let v = inner.get("firewall", "FileID=3")?;
        Ok(json!({ "meta": meta(&inner), "firewall": normalize_firewall(&v) }))
    })
    .await;
    respond(res)
}

async fn api_logout(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let _ = tokio::task::spawn_blocking(move || inner.logout()).await;
    Json(json!({ "ok": true })).into_response()
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(
    name = "dlinkctl-server",
    about = "Console web moderne pour routeur D-Link DWR-932C",
    after_help = "N'utilise cet outil que sur un routeur qui t'appartient."
)]
struct Args {
    /// IP du routeur
    #[arg(long, default_value = DEFAULT_HOST)]
    host: String,

    /// Nom d'utilisateur de l'interface d'admin
    #[arg(long, default_value = DEFAULT_USER)]
    user: String,

    /// Mot de passe admin (sinon ROUTER_PASSWORD, sinon demandé)
    #[arg(long)]
    password: Option<String>,

    /// Adresse d'écoute du serveur web
    #[arg(long, default_value = "127.0.0.1:8080")]
    bind: String,

    /// Utiliser les données de démo (aucun routeur requis)
    #[arg(long)]
    demo: bool,

    /// Dossier des fichiers statiques
    #[arg(long, default_value = concat!(env!("CARGO_MANIFEST_DIR"), "/web"))]
    web_dir: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let password = if args.demo {
        args.password
            .clone()
            .or_else(|| std::env::var("ROUTER_PASSWORD").ok())
            .unwrap_or_default()
    } else {
        match args
            .password
            .clone()
            .or_else(|| std::env::var("ROUTER_PASSWORD").ok())
        {
            Some(p) => p,
            None => rpassword::prompt_password(format!(
                "Mot de passe admin pour {}@{} : ",
                args.user, args.host
            ))?,
        }
    };

    let inner = Arc::new(Inner {
        host: args.host.clone(),
        user: args.user.clone(),
        password,
        demo: args.demo,
        state: Mutex::new(Cache {
            router: None,
            cache: HashMap::new(),
        }),
    });

    let serve = ServeDir::new(&args.web_dir)
        .not_found_service(ServeFile::new(format!("{}/index.html", args.web_dir)));

    let app = AxumRouter::new()
        .route("/api/health", get(api_health))
        .route("/api/overview", get(api_overview))
        .route("/api/audit", get(api_audit))
        .route("/api/info", get(api_info))
        .route("/api/wifi", get(api_wifi))
        .route("/api/clients", get(api_clients))
        .route("/api/lan", get(api_lan))
        .route("/api/apn", get(api_apn))
        .route("/api/status", get(api_status))
        .route("/api/firewall", get(api_firewall))
        .route("/api/logout", post(api_logout))
        .fallback_service(serve)
        .with_state(App { inner });

    let listener = tokio::net::TcpListener::bind(&args.bind).await?;
    let mode = if args.demo { "démo" } else { "live" };
    println!("dlinkctl — console web ({mode})");
    println!("  ➜  http://{}", args.bind);
    println!("  routeur : {} (utilisateur {})", args.host, args.user);
    if !args.bind.starts_with("127.0.0.1") && !args.bind.starts_with("localhost") {
        eprintln!(
            "⚠️  Le serveur écoute sur {}. Toute personne du réseau peut accéder à \
             l'admin : réserve-le à 127.0.0.1.",
            args.bind
        );
    }

    axum::serve(listener, app).await?;
    Ok(())
}
