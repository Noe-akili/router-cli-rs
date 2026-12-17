//! API HTTP/JSON du contrôleur et service de l'interface web.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{bail, Result};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tower_http::services::{ServeDir, ServeFile};

use crate::controller::{as_bool, as_i64, as_str, model, Config, Inner};
use crate::{encode_passwd, uri_encode};

// ---------------------------------------------------------------------------
// État et helpers HTTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct App {
    inner: Arc<Inner>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "error": { "code": status.as_u16(), "message": message.into() } })),
    )
        .into_response()
}

fn error_status(e: &anyhow::Error) -> StatusCode {
    let msg = e.to_string();
    if msg.contains("désactivées") || msg.contains("confirmation") {
        StatusCode::FORBIDDEN
    } else if msg.contains("401") || msg.contains("session") {
        StatusCode::UNAUTHORIZED
    } else if msg.contains("invalide")
        || msg.contains("requis")
        || msg.contains("refusée")
        || msg.contains("introuvable")
    {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::BAD_GATEWAY
    }
}

async fn execute(inner: Arc<Inner>, payload: Value) -> Response {
    match tokio::task::spawn_blocking(move || inner.write(&payload)).await {
        Ok(Ok(v)) => {
            if let Some(status) = v.get("cmd_status").and_then(Value::as_str) {
                if status.eq_ignore_ascii_case("fail") {
                    return error(
                        StatusCode::BAD_GATEWAY,
                        format!("le routeur a refusé l'écriture (cmd_status = {status})"),
                    );
                }
            }
            Json(json!({ "ok": true, "result": v })).into_response()
        }
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn run<F>(inner: Arc<Inner>, f: F) -> Response
where
    F: FnOnce(&Inner) -> Result<Value> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || f(&inner)).await {
        Ok(Ok(v)) => Json(json!({ "ok": true, "result": v })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn read_domain(
    app: App,
    keys: &'static [&'static str],
    build: fn(&BTreeMap<String, Value>) -> Value,
) -> Response {
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || {
        let mut b = BTreeMap::new();
        for key in keys {
            b.insert(key.to_string(), inner.read(key).unwrap_or(Value::Null));
        }
        let mut value = build(&b);
        value["meta"] = inner.meta();
        value
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn get_raw<'a>(b: &'a BTreeMap<String, Value>, key: &str) -> &'a Value {
    b.get(key).unwrap_or(&Value::Null)
}

// ---------------------------------------------------------------------------
// Constructeurs de vues
// ---------------------------------------------------------------------------

fn build_system(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "info": model::info_view(get_raw(b, "info"), false),
        "account": model::account_view(get_raw(b, "account")),
        "time": get_raw(b, "time"),
        "firmware": get_raw(b, "firmware"),
        "power": get_raw(b, "power"),
        "lcd": get_raw(b, "lcd"),
        "logs": get_raw(b, "logs"),
    })
}

fn build_wifi(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "config": model::wifi_view(get_raw(b, "wifi"), false),
        "clients": model::clients_view(get_raw(b, "clients")),
        "wps": get_raw(b, "wifi").pointer("/wifi/WPS").cloned().unwrap_or(Value::Null),
    })
}

fn build_internet(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "status": model::status_view(get_raw(b, "status")),
        "apn": model::apn_view(get_raw(b, "apn")),
        "sim": get_raw(b, "apn").pointer("/modem/INFO").cloned().unwrap_or(Value::Null),
        "operators": get_raw(b, "plmn"),
        "operator_list": get_raw(b, "plmnlist"),
    })
}

fn build_lan(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "config": model::lan_view(get_raw(b, "lan")),
        "leases": model::clients_view(get_raw(b, "clients")),
    })
}

fn build_firewall(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "config": model::firewall_view(get_raw(b, "firewall")),
        "url_filter": get_raw(b, "firewall").pointer("/URL_Filter").cloned().unwrap_or(Value::Null),
        "port_forward": get_raw(b, "portfwd"),
        "ip_filter": get_raw(b, "ipfilter"),
    })
}

fn build_apps(b: &BTreeMap<String, Value>) -> Value {
    json!({
        "sms": model::sms_view(
            get_raw(b, "sms_inbox"),
            get_raw(b, "sms_drafts"),
            get_raw(b, "sms_capacity"),
        ),
        "ussd": get_raw(b, "ussd"),
        "diagnostics": {
            "ping": get_raw(b, "ping"),
            "traceroute": get_raw(b, "tracert"),
        },
    })
}

// ---------------------------------------------------------------------------
// Session / état
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct RevealQuery {
    #[serde(default)]
    reveal: Option<u8>,
}

async fn health(State(app): State<App>) -> Response {
    Json(json!({
        "status": "ok",
        "mode": app.inner.mode(),
        "host": app.inner.cfg().host,
        "allow_write": app.inner.cfg().allow_write,
        "version": "controller/1",
    }))
    .into_response()
}

async fn meta(State(app): State<App>) -> Response {
    Json(app.inner.meta()).into_response()
}

async fn session(State(app): State<App>) -> Response {
    Json(json!({
        "meta": app.inner.meta(),
        "authenticated": app.inner.cfg().demo || session_active(&app.inner),
    }))
    .into_response()
}

fn session_active(inner: &Inner) -> bool {
    inner.read("info").is_ok()
}

async fn login(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || inner.login()).await {
        Ok(Ok(())) => Json(json!({ "ok": true, "meta": app.inner.meta() })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn logout(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    let _ = tokio::task::spawn_blocking(move || inner.logout()).await;
    Json(json!({ "ok": true })).into_response()
}

async fn state(State(app): State<App>, Query(q): Query<RevealQuery>) -> Response {
    let reveal = q.reveal.unwrap_or(0) == 1;
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || inner.snapshot(reveal)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn audit(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || inner.audit()).await {
        Ok(v) => Json(json!({ "meta": app.inner.meta(), "audit": v })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Lectures par domaine
// ---------------------------------------------------------------------------

async fn system(State(app): State<App>) -> Response {
    read_domain(
        app,
        &[
            "info", "account", "time", "firmware", "power", "lcd", "logs",
        ],
        build_system,
    )
    .await
}

async fn system_info(State(app): State<App>, Query(q): Query<RevealQuery>) -> Response {
    let reveal = q.reveal.unwrap_or(0) == 1;
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || {
        json!({
            "meta": inner.meta(),
            "info": model::info_view(&inner.read("info").unwrap_or(Value::Null), reveal),
            "account": model::account_view(&inner.read("account").unwrap_or(Value::Null)),
        })
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn system_logs(State(app): State<App>) -> Response {
    read_domain(app, &["logs"], |b| json!({ "logs": get_raw(b, "logs") })).await
}

async fn system_time(State(app): State<App>) -> Response {
    read_domain(app, &["time"], |b| json!({ "time": get_raw(b, "time") })).await
}

async fn system_firmware(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["firmware"],
        |b| json!({ "firmware": get_raw(b, "firmware") }),
    )
    .await
}

async fn wifi(State(app): State<App>) -> Response {
    read_domain(app, &["wifi", "clients"], build_wifi).await
}

async fn wifi_clients(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["clients"],
        |b| json!({ "clients": model::clients_view(get_raw(b, "clients")) }),
    )
    .await
}

async fn wifi_wps(State(app): State<App>) -> Response {
    read_domain(app, &["wifi"], |b| {
        json!({ "wps": get_raw(b, "wifi").pointer("/wifi/WPS").cloned().unwrap_or(Value::Null) })
    })
    .await
}

async fn internet(State(app): State<App>) -> Response {
    read_domain(app, &["status", "apn", "plmn"], build_internet).await
}

async fn internet_status(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["status"],
        |b| json!({ "status": model::status_view(get_raw(b, "status")) }),
    )
    .await
}

async fn internet_apn(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["apn"],
        |b| json!({ "apn": model::apn_view(get_raw(b, "apn")) }),
    )
    .await
}

async fn internet_sim(State(app): State<App>) -> Response {
    read_domain(app, &["apn"], |b| {
        json!({ "sim": get_raw(b, "apn").pointer("/modem/INFO").cloned().unwrap_or(Value::Null) })
    })
    .await
}

async fn internet_usage(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["status"],
        |b| json!({ "usage": model::status_view(get_raw(b, "status")) }),
    )
    .await
}

async fn internet_operators(State(app): State<App>) -> Response {
    read_domain(app, &["plmn", "plmnlist"], |b| {
        json!({
            "operators": get_raw(b, "plmn"),
            "operator_list": get_raw(b, "plmnlist"),
        })
    })
    .await
}

async fn lan(State(app): State<App>) -> Response {
    read_domain(app, &["lan", "clients"], build_lan).await
}

async fn lan_leases(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["clients"],
        |b| json!({ "leases": model::clients_view(get_raw(b, "clients")) }),
    )
    .await
}

async fn firewall(State(app): State<App>) -> Response {
    read_domain(app, &["firewall", "portfwd", "ipfilter"], build_firewall).await
}

async fn firewall_port_forward(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["portfwd"],
        |b| json!({ "port_forward": get_raw(b, "portfwd") }),
    )
    .await
}

async fn firewall_ip_filter(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["ipfilter"],
        |b| json!({ "ip_filter": get_raw(b, "ipfilter") }),
    )
    .await
}

async fn firewall_url_filter(State(app): State<App>) -> Response {
    read_domain(app, &["firewall"], |b| {
        json!({ "url_filter": get_raw(b, "firewall").pointer("/URL_Filter").cloned().unwrap_or(Value::Null) })
    })
    .await
}

async fn apps(State(app): State<App>) -> Response {
    read_domain(
        app,
        &[
            "sms_inbox",
            "sms_drafts",
            "sms_capacity",
            "ussd",
            "ping",
            "tracert",
        ],
        build_apps,
    )
    .await
}

async fn apps_sms(State(app): State<App>) -> Response {
    read_domain(
        app,
        &["sms_inbox", "sms_drafts", "sms_capacity"],
        build_apps,
    )
    .await
}

async fn apps_ussd(State(app): State<App>) -> Response {
    read_domain(app, &["ussd"], |b| json!({ "ussd": get_raw(b, "ussd") })).await
}

async fn apps_diagnostics(State(app): State<App>) -> Response {
    read_domain(app, &["ping", "tracert"], |b| {
        json!({
            "ping": get_raw(b, "ping"),
            "traceroute": get_raw(b, "tracert"),
        })
    })
    .await
}

// ---------------------------------------------------------------------------
// Confirmations pour actions sensibles
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ConfirmBody {
    #[serde(default)]
    confirm_token: Option<String>,
    #[serde(default)]
    payload: Option<Value>,
}

fn confirm_warning(action: &str) -> Option<&'static str> {
    Some(match action {
        "system.reboot" => "Le routeur va redémarrer et couper le réseau quelques minutes.",
        "system.factory-reset" => "Réinitialisation usine : toute la configuration sera perdue.",
        "wifi.security" => "Modifier la sécurité Wi-Fi peut déconnecter tous les appareils.",
        _ => return None,
    })
}

async fn prepare(State(app): State<App>, Path(action): Path<String>) -> Response {
    let Some(warning) = confirm_warning(&action) else {
        return error(StatusCode::BAD_REQUEST, "action inconnue");
    };
    Json(app.inner.prepare_confirm(&action, warning)).into_response()
}

fn wifi_security_payload(body: &Value) -> Value {
    let mut ap1 = Map::new();
    ap1.insert("ssid".into(), json!(uri_encode(&as_str(body, "ssid", ""))));
    ap1.insert(
        "hidden".into(),
        json!(as_bool(body, "hidden", false) as i64),
    );
    ap1.insert("security".into(), json!(as_i64(body, "security", 3)));
    ap1.insert("wpa_auth".into(), json!(as_i64(body, "wpa_auth", 5)));
    if let Some(pass) = body.get("passphrase").and_then(Value::as_str) {
        ap1.insert("wpa_passphrase".into(), json!(encode_passwd(pass)));
    }
    if let Some(key) = body.get("wep_key").and_then(Value::as_str) {
        ap1.insert("wep_key".into(), json!(encode_passwd(key)));
    }
    if body.get("wep_key_index").is_some() {
        ap1.insert(
            "wep_key_index".into(),
            json!(as_i64(body, "wep_key_index", 0)),
        );
    }
    json!({ "CfgType": "wifi_ap", "AP1": Value::Object(ap1) })
}

fn action_payload(action: &str, payload: Option<Value>) -> Result<Value> {
    Ok(match action {
        "system.reboot" => json!({ "CfgType": "reboot_reset", "cmd": "reboot" }),
        "system.factory-reset" => json!({ "CfgType": "reboot_reset", "cmd": "reset" }),
        "wifi.security" => {
            let body = payload.ok_or_else(|| anyhow::anyhow!("payload requis"))?;
            wifi_security_payload(&body)
        }
        other => bail!("action inconnue : {other}"),
    })
}

async fn commit(
    State(app): State<App>,
    Path(action): Path<String>,
    Json(body): Json<ConfirmBody>,
) -> Response {
    let inner = app.inner.clone();
    let token = body.confirm_token.unwrap_or_default();
    let payload = body.payload;
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        inner.consume_confirm(&action, &token)?;
        let payload = action_payload(&action, payload)?;
        inner.write(&payload)
    })
    .await
    {
        Ok(Ok(v)) => Json(json!({ "ok": true, "result": v })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn dangerous(inner: Arc<Inner>, action: &'static str, body: Value) -> Response {
    let token = as_str(&body, "confirm_token", "");
    let payload = body.get("payload").cloned();
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        inner.consume_confirm(action, &token)?;
        let payload = action_payload(action, payload)?;
        inner.write(&payload)
    })
    .await
    {
        Ok(Ok(v)) => Json(json!({ "ok": true, "result": v })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Écritures Wi-Fi
// ---------------------------------------------------------------------------

async fn wifi_radio(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let payload = json!({
        "CfgType": "wifi_ap",
        "AP1": {
            "enable": as_bool(&body, "enable", true) as i64,
            "channel": as_i64(&body, "channel", 1),
            "bm_wlan_mode": as_i64(&body, "mode", 2),
            "ch_width": as_i64(&body, "width", 1),
        }
    });
    execute(app.inner.clone(), payload).await
}

async fn wifi_security(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let token = as_str(&body, "confirm_token", "");
    let payload = wifi_security_payload(&body);

    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        inner.consume_confirm("wifi.security", &token)?;
        inner.write(&payload)
    })
    .await
    {
        Ok(Ok(v)) => Json(json!({ "ok": true, "result": v })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn wifi_wps_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mut payload = Map::new();
    payload.insert("CfgType".into(), json!("wps"));
    if body.get("enable").is_some() {
        payload.insert(
            "enable".into(),
            json!(as_bool(&body, "enable", true) as i64),
        );
    }
    if body.get("use_pin_mode").is_some() {
        payload.insert(
            "use_pin_mode".into(),
            json!(as_i64(&body, "use_pin_mode", 0)),
        );
    }
    if let Some(pin) = body.get("pin").and_then(Value::as_str) {
        payload.insert("enrollee_pin".into(), json!(pin));
    }
    execute(app.inner.clone(), Value::Object(payload)).await
}

async fn wps_start(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mode = as_str(&body, "mode", "pbc");
    let payload = if mode == "pin" {
        json!({
            "CfgType": "wps_action",
            "cmd": "pin_start",
            "use_pin_mode": 1,
            "wps_pin": as_str(&body, "pin", ""),
        })
    } else {
        json!({ "CfgType": "wps_action", "cmd": "pbc_start" })
    };
    execute(app.inner.clone(), payload).await
}

async fn wps_stop(State(app): State<App>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "wps_action", "cmd": "wps_stop" }),
    )
    .await
}

async fn wifi_genkey(State(app): State<App>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "wifi_genkey", "cmd": "random_wpa2key" }),
    )
    .await
}

async fn wifi_mac_mode(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "mac_filter_list", "mode": as_i64(&body, "mode", 0) }),
    )
    .await
}

async fn wifi_mac_add(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mac = as_str(&body, "mac", "").to_lowercase();
    if mac.is_empty() {
        return error(StatusCode::BAD_REQUEST, "mac requis");
    }
    let keyid = if let Some(key) = body.get("keyid").and_then(Value::as_str) {
        key.to_string()
    } else if as_str(&body, "type", "white") == "black" {
        format!("x_mac{}", crate::controller::now_epoch())
    } else {
        format!("o_mac{}", crate::controller::now_epoch())
    };
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "WiFi_2.4G_MAC_Filter_List",
            "type": "add",
            "num": 1,
            "keyid0": keyid,
            "macaddr0": mac,
        }),
    )
    .await
}

async fn wifi_mac_delete(State(app): State<App>, Path(key): Path<String>) -> Response {
    // Le firmware attend `type: "del"` et `keyid` (clés séparées par des virgules).
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "WiFi_2.4G_MAC_Filter_List",
            "type": "del",
            "keyid": key,
        }),
    )
    .await
}

async fn wifi_mac_block(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mac = as_str(&body, "mac", "");
    run(app.inner.clone(), move |inner| inner.block_mac(&mac)).await
}

async fn wifi_mac_unblock(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mac = as_str(&body, "mac", "");
    run(app.inner.clone(), move |inner| inner.unblock_mac(&mac)).await
}

// ---------------------------------------------------------------------------
// Écritures Internet / SIM
// ---------------------------------------------------------------------------

async fn internet_apn_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let profile = as_str(&body, "profile", "APN_0");
    let apn = json!({
        "type": as_i64(&body, "type", 0),
        "apn": uri_encode(&as_str(&body, "apn", "")),
        "uname": uri_encode(&as_str(&body, "username", "")),
        "passwd": uri_encode(&as_str(&body, "password", "")),
        "re_passwd": as_str(&body, "password", ""),
        "auth": as_i64(&body, "auth", 0),
        "pdp_type": as_i64(&body, "pdp_type", 0),
    });
    let mut payload = Map::new();
    payload.insert("CfgType".into(), json!("apn"));
    payload.insert(profile, apn);
    execute(app.inner.clone(), Value::Object(payload)).await
}

async fn internet_connect_mode(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "apn",
            "COMMON": {
                "auto_conx": as_bool(&body, "auto_connect", true) as i64,
                "roaming_conx": as_bool(&body, "roaming", false) as i64,
                "netpref_value": as_str(&body, "netpref", "0"),
            }
        }),
    )
    .await
}

async fn internet_connect(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let ifc = as_str(&body, "interface", "lte");
    execute(
        app.inner.clone(),
        json!({ "CfgType": "connect_btn", "connect": 1, "ifc": ifc }),
    )
    .await
}

async fn internet_disconnect(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let ifc = as_str(&body, "interface", "lte");
    execute(
        app.inner.clone(),
        json!({ "CfgType": "connect_btn", "connect": 0, "ifc": ifc }),
    )
    .await
}

async fn internet_usage_reset(State(app): State<App>) -> Response {
    execute(app.inner.clone(), json!({ "CfgType": "reset_netstat" })).await
}

async fn internet_scan(State(app): State<App>) -> Response {
    execute(app.inner.clone(), json!({ "CfgType": "plmn_search" })).await
}

async fn internet_operator(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "plmn",
            "sel_mode": as_i64(&body, "sel_mode", 1),
            "oper_name": as_str(&body, "name", ""),
            "mcc": as_i64(&body, "mcc", 0),
            "mnc": as_i64(&body, "mnc", 0),
            "rat": as_str(&body, "rat", "0x02"),
        }),
    )
    .await
}

async fn internet_pin(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let action = as_str(&body, "action", "");
    let (cmd, extra): (i64, Value) = match action.as_str() {
        "enable" => (0, json!({})),
        "disable" => (1, json!({})),
        "unlock" => (2, json!({})),
        "unblock" => (3, json!({ "puk_code": as_str(&body, "puk", "") })),
        "change" => (4, json!({ "new_pin": as_str(&body, "new_pin", "") })),
        _ => return error(StatusCode::BAD_REQUEST, "action PIN inconnue"),
    };
    let mut payload = json!({
        "CfgType": "pin_action",
        "cmd": cmd,
        "pin_code": as_str(&body, "pin", ""),
    });
    if let Some(map) = payload.as_object_mut() {
        if let Some(extra) = extra.as_object() {
            for (k, v) in extra {
                map.insert(k.clone(), v.clone());
            }
        }
    }
    execute(app.inner.clone(), payload).await
}

// ---------------------------------------------------------------------------
// Écritures LAN / pare-feu
// ---------------------------------------------------------------------------

async fn lan_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "lan_setup",
            "ip4_addr": as_str(&body, "ip", ""),
            "ip4_subnet_mask": as_i64(&body, "mask", 24),
            "enable": as_bool(&body, "dhcp_enabled", true) as i64,
            "start_ip": as_str(&body, "start_ip", ""),
            "num": as_i64(&body, "pool_size", 0),
        }),
    )
    .await
}

async fn firewall_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "FileID": 3,
            "Firewall_Enable": as_bool(&body, "enabled", true) as i64,
            "Policy": as_i64(&body, "policy", 0),
        }),
    )
    .await
}

async fn firewall_dmz(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "FileID": 3,
            "DMZ": {
                "enable": as_bool(&body, "enabled", false) as i64,
                "ip": as_str(&body, "ip", ""),
            }
        }),
    )
    .await
}

async fn firewall_wan(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "FileID": 3,
            "WAN_ACCESS": {
                "v4_allow": as_i64(&body, "allow", 0),
                "port": as_i64(&body, "port", 80),
            }
        }),
    )
    .await
}

async fn firewall_upnp(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "FileID": 3,
            "Upnp": { "enable": as_i64(&body, "enable", 0) }
        }),
    )
    .await
}

async fn port_forward_add(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let index = as_i64(&body, "index", 0);
    let mut payload = Map::new();
    payload.insert("FileID".into(), json!(7));
    payload.insert(
        format!("PF_{index}"),
        json!({
            "inn_ip1": as_str(&body, "ip", ""),
            "proto": as_i64(&body, "protocol", 6),
            "dst_port1": as_i64(&body, "port1", 0),
            "dst_port2": as_i64(&body, "port2", as_i64(&body, "port1", 0)),
        }),
    );
    execute(app.inner.clone(), Value::Object(payload)).await
}

async fn port_forward_delete(State(app): State<App>, Path(tag): Path<String>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "PF_action", "act": "delete", "sect": tag }),
    )
    .await
}

async fn ip_filter_add(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "set_ipfilter",
            "sec_name": as_str(&body, "section", "IPF_0"),
            "src_ip": as_str(&body, "src_ip", ""),
            "src_ip_subnet": as_str(&body, "src_ip_subnet", "255.255.255.255"),
            "dst_ip": as_str(&body, "dst_ip", ""),
            "dst_ip_subnet": as_str(&body, "dst_ip_subnet", "255.255.255.255"),
            "src_port1": as_i64(&body, "src_port1", 0),
            "src_port2": as_i64(&body, "src_port2", 0),
            "dst_port1": as_i64(&body, "dst_port1", 0),
            "dst_port2": as_i64(&body, "dst_port2", 0),
            "proto": as_i64(&body, "protocol", 0),
            "enable": as_bool(&body, "enabled", true) as i64,
        }),
    )
    .await
}

async fn ip_filter_delete(State(app): State<App>, Path(tag): Path<String>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "IPFli_action", "act": "delete", "sect": tag }),
    )
    .await
}

async fn url_filter_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let keywords = as_str(&body, "keyword", "");
    let encoded = keywords
        .split(',')
        .map(|k| uri_encode(k.trim()))
        .collect::<Vec<_>>()
        .join(",");
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "set_urlfilter",
            "keyword": encoded,
            "enable": as_bool(&body, "enabled", false) as i64,
        }),
    )
    .await
}

// ---------------------------------------------------------------------------
// Écritures système
// ---------------------------------------------------------------------------

async fn system_time_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    if let Some(date) = body.get("date").and_then(Value::as_str) {
        return execute(
            app.inner.clone(),
            json!({ "CfgType": "set_date", "date": date }),
        )
        .await;
    }
    let mut sntp = Map::new();
    for key in [
        "enable",
        "timezone",
        "update_period",
        "server1",
        "server2",
        "server3",
        "daylight_enable",
        "daylight_start_m",
        "daylight_start_w",
        "daylight_end_m",
        "daylight_end_w",
    ] {
        if let Some(v) = body.get(key) {
            sntp.insert(key.to_string(), v.clone());
        }
    }
    execute(
        app.inner.clone(),
        json!({ "FileID": 1, "SNTP": Value::Object(sntp) }),
    )
    .await
}

async fn system_account_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mut device = Map::new();
    if body.get("username").is_some() {
        device.insert("web_usrname".into(), json!(as_str(&body, "username", "")));
    }
    if let Some(pass) = body.get("password").and_then(Value::as_str) {
        device.insert("web_passwd".into(), json!(encode_passwd(pass)));
    }
    if body.get("login_timeout").is_some() {
        device.insert(
            "login_timeout".into(),
            json!(as_i64(&body, "login_timeout", 10)),
        );
    }
    execute(
        app.inner.clone(),
        json!({ "FileID": 1, "DEVICE": Value::Object(device) }),
    )
    .await
}

async fn system_language_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "FileID": 1, "DEVICE": { "language": as_i64(&body, "language", 1) } }),
    )
    .await
}

async fn system_power_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mut payload = body.clone();
    if let Some(map) = payload.as_object_mut() {
        map.remove("confirm_token");
        map.insert("CfgType".into(), json!("pwr_manag"));
    }
    execute(app.inner.clone(), payload).await
}

async fn system_lcd_set(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let mut payload = body.clone();
    if let Some(map) = payload.as_object_mut() {
        map.remove("confirm_token");
        map.insert("CfgType".into(), json!("lcd_status"));
    }
    execute(app.inner.clone(), payload).await
}

async fn system_backup(State(app): State<App>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "backup", "file": ["sms", "router"] }),
    )
    .await
}

async fn system_reboot(State(app): State<App>, Json(body): Json<Value>) -> Response {
    dangerous(app.inner.clone(), "system.reboot", body).await
}

async fn system_factory_reset(State(app): State<App>, Json(body): Json<Value>) -> Response {
    dangerous(app.inner.clone(), "system.factory-reset", body).await
}

async fn upload_file(
    app: App,
    headers: HeaderMap,
    bytes: Bytes,
    field_name: &'static str,
    default_name: &'static str,
) -> Response {
    let filename = headers
        .get("x-filename")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(default_name)
        .to_string();
    let boundary = format!("----dlinkctl{}", crate::controller::now_epoch());
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field_name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let inner = app.inner.clone();
    let content_type = format!("multipart/form-data; boundary={boundary}");
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        let value = inner.post_bytes("/webupload.cgi", &content_type, &body)?;
        inner.journal(
            "write.upload",
            &json!({ "file": filename, "field": field_name, "bytes": bytes.len() }),
        );
        Ok(value)
    })
    .await
    {
        Ok(Ok(v)) => Json(json!({ "ok": true, "result": v })).into_response(),
        Ok(Err(e)) => error(error_status(&e), e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn firmware_upload(State(app): State<App>, headers: HeaderMap, bytes: Bytes) -> Response {
    upload_file(app, headers, bytes, "WebFUpload", "firmware.bin").await
}

async fn restore_upload(State(app): State<App>, headers: HeaderMap, bytes: Bytes) -> Response {
    upload_file(app, headers, bytes, "WebCFGUpload", "config.sav").await
}

// ---------------------------------------------------------------------------
// Applications : SMS / USSD
// ---------------------------------------------------------------------------

async fn sms_send(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let phones = match body.get("phones") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::String(s)) => s.clone(),
        _ => as_str(&body, "phone", ""),
    };
    execute(
        app.inner.clone(),
        json!({
            "CfgType": "sms_action",
            "type": "sms_send",
            "msg": as_str(&body, "message", ""),
            "phone_list": phones,
        }),
    )
    .await
}

async fn sms_delete(State(app): State<App>, Path(tag): Path<String>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "sms_action", "type": "inbox", "cmd": "del", "tag": tag }),
    )
    .await
}

async fn sms_read(State(app): State<App>, Path(tag): Path<String>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "sms_action", "type": "inbox", "cmd": "set_read", "tag": tag }),
    )
    .await
}

fn sms_phones(body: &Value) -> String {
    match body.get("phones") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::String(s)) => s.clone(),
        _ => as_str(body, "phone", ""),
    }
}

async fn sms_draft_save(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let tag = as_str(&body, "tag", "");
    let (cmd, extra) = if tag.is_empty() {
        ("add", json!({}))
    } else {
        ("edit", json!({ "tag": tag }))
    };
    let mut payload = json!({
        "CfgType": "sms_action",
        "type": "draft",
        "cmd": cmd,
        "msg": as_str(&body, "message", ""),
        "phone_list": sms_phones(&body),
    });
    if let Some(map) = payload.as_object_mut() {
        for (k, v) in extra.as_object().into_iter().flatten() {
            map.insert(k.clone(), v.clone());
        }
    }
    execute(app.inner.clone(), payload).await
}

async fn sms_draft_delete(State(app): State<App>, Path(tag): Path<String>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "sms_action", "type": "draft", "cmd": "del", "tag": tag }),
    )
    .await
}

// ---------------------------------------------------------------------------
// Profils de routeurs
// ---------------------------------------------------------------------------

async fn profiles_list(State(app): State<App>) -> Response {
    Json(app.inner.profiles_json()).into_response()
}

async fn profile_create(State(app): State<App>, Json(body): Json<Value>) -> Response {
    run(app.inner.clone(), move |inner| inner.create_profile(&body)).await
}

async fn profile_update(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    run(app.inner.clone(), move |inner| {
        inner.update_profile(&id, &body)
    })
    .await
}

async fn profile_delete(State(app): State<App>, Path(id): Path<String>) -> Response {
    run(app.inner.clone(), move |inner| {
        inner.delete_profile(&id)?;
        Ok(json!({ "deleted": id }))
    })
    .await
}

async fn profile_activate(State(app): State<App>, Path(id): Path<String>) -> Response {
    run(app.inner.clone(), move |inner| inner.activate_profile(&id)).await
}

// ---------------------------------------------------------------------------
// Journal d'audit du contrôleur
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct JournalQuery {
    #[serde(default)]
    limit: Option<usize>,
}

async fn journal(State(app): State<App>, Query(q): Query<JournalQuery>) -> Response {
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);
    let path = app.inner.cfg().data_dir.join("controller-audit.log");
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let mut entries: Vec<Value> = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|_| json!({ "raw": l })))
        .collect();
    let total = entries.len();
    if entries.len() > limit {
        entries = entries.split_off(total - limit);
    }
    Json(json!({
        "meta": app.inner.meta(),
        "total": total,
        "entries": entries,
    }))
    .into_response()
}

async fn ussd_send(State(app): State<App>, Json(body): Json<Value>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "do_ussd", "cmd": "send", "code": as_str(&body, "code", "") }),
    )
    .await
}

async fn ussd_cancel(State(app): State<App>) -> Response {
    execute(
        app.inner.clone(),
        json!({ "CfgType": "do_ussd", "cmd": "cancel" }),
    )
    .await
}

// ---------------------------------------------------------------------------
// Compatibilité avec l'ancien front (`/api/...`)
// ---------------------------------------------------------------------------

async fn compat_overview(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || {
        let snap = inner.snapshot(false);
        let mut wifi = snap["wifi"]["config"].clone();
        wifi["wps_enabled"] = json!(snap
            .pointer("/wifi/config/wps/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false));
        wifi["wps_pin"] = snap
            .pointer("/wifi/config/wps/pin")
            .cloned()
            .unwrap_or(Value::Null);
        wifi["mac_filter"] = snap
            .pointer("/wifi/config/mac_filter")
            .cloned()
            .unwrap_or(Value::Null);
        let profiles = inner.profiles_json();
        json!({
            "meta": snap["meta"].clone(),
            "profiles": profiles,
            "info": snap["system"]["info"].clone(),
            "system": snap["system"].clone(),
            "wifi": wifi,
            "clients": snap["wifi"]["clients"].clone(),
            "lan": snap["lan"]["config"].clone(),
            "status": snap["internet"]["status"].clone(),
            "firewall": snap["firewall"]["config"].clone(),
            "url_filter": snap["firewall"]["url_filter"].clone(),
            "port_forward": snap["firewall"]["port_forward"].clone(),
            "ip_filter": snap["firewall"]["ip_filter"].clone(),
            "apn": snap["internet"]["apn"].clone(),
            "operators": snap["internet"]["operators"].clone(),
            "operator_list": snap["internet"]["operator_list"].clone(),
            "applications": snap["applications"].clone(),
            "audit": snap["audit"].clone(),
        })
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn compat_audit(State(app): State<App>) -> Response {
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(
        move || json!({ "meta": inner.meta(), "audit": inner.audit() }),
    )
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn compat_wifi(State(app): State<App>, Query(q): Query<RevealQuery>) -> Response {
    let reveal = q.reveal.unwrap_or(0) == 1;
    let inner = app.inner.clone();
    match tokio::task::spawn_blocking(move || {
        let snap = inner.snapshot(reveal);
        let mut wifi = snap["wifi"]["config"].clone();
        wifi["password"] = if reveal {
            wifi["wpa_passphrase"].clone()
        } else {
            json!("")
        };
        wifi["wps_enabled"] = json!(snap
            .pointer("/wifi/config/wps/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false));
        wifi["wps_pin"] = snap
            .pointer("/wifi/config/wps/pin")
            .cloned()
            .unwrap_or(Value::Null);
        json!({ "meta": snap["meta"].clone(), "wifi": wifi })
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Routage
// ---------------------------------------------------------------------------

pub fn router(inner: Arc<Inner>) -> Router {
    let web = ServeDir::new(&inner.cfg().web_dir).not_found_service(ServeFile::new(format!(
        "{}/index.html",
        inner.cfg().web_dir.display()
    )));

    let api = Router::new()
        .route("/health", get(health))
        .route("/meta", get(meta))
        .route("/session", get(session))
        .route("/session/login", post(login))
        .route("/session/logout", post(logout))
        .route("/state", get(state))
        .route("/audit", get(audit))
        .route("/journal", get(journal))
        // lectures
        .route("/system", get(system))
        .route("/system/info", get(system_info))
        .route("/system/logs", get(system_logs))
        .route("/system/time", get(system_time))
        .route("/system/firmware", get(system_firmware))
        .route("/wifi", get(wifi))
        .route("/wifi/clients", get(wifi_clients))
        .route("/wifi/wps", get(wifi_wps))
        .route("/internet", get(internet))
        .route("/internet/status", get(internet_status))
        .route("/internet/apn", get(internet_apn))
        .route("/internet/sim", get(internet_sim))
        .route("/internet/usage", get(internet_usage))
        .route("/internet/operators", get(internet_operators))
        .route("/lan", get(lan))
        .route("/lan/leases", get(lan_leases))
        .route("/firewall", get(firewall))
        .route("/firewall/port-forward", get(firewall_port_forward))
        .route("/firewall/ip-filter", get(firewall_ip_filter))
        .route("/firewall/url-filter", get(firewall_url_filter))
        .route("/apps", get(apps))
        .route("/apps/sms", get(apps_sms))
        .route("/apps/ussd", get(apps_ussd))
        .route("/apps/diagnostics", get(apps_diagnostics))
        // confirmations
        .route("/actions/:action/prepare", post(prepare))
        .route("/actions/:action/commit", post(commit))
        // écritures Wi-Fi
        .route("/wifi/radio", put(wifi_radio))
        .route("/wifi/security", put(wifi_security))
        .route("/wifi/wps", put(wifi_wps_set))
        .route("/wifi/wps/start", post(wps_start))
        .route("/wifi/wps/stop", post(wps_stop))
        .route("/wifi/password/generate", post(wifi_genkey))
        .route("/wifi/mac-filter", put(wifi_mac_mode))
        .route("/wifi/mac-filter/entries", post(wifi_mac_add))
        .route("/wifi/mac-filter/entries/:key", delete(wifi_mac_delete))
        .route("/wifi/mac-filter/block", post(wifi_mac_block))
        .route("/wifi/mac-filter/unblock", post(wifi_mac_unblock))
        // profils de routeurs
        .route("/profiles", get(profiles_list).post(profile_create))
        .route("/profiles/:id", put(profile_update).delete(profile_delete))
        .route("/profiles/:id/activate", post(profile_activate))
        // écritures Internet
        .route("/internet/apn", put(internet_apn_set))
        .route("/internet/connect-mode", put(internet_connect_mode))
        .route("/internet/connect", post(internet_connect))
        .route("/internet/disconnect", post(internet_disconnect))
        .route("/internet/usage/reset", post(internet_usage_reset))
        .route("/internet/operators/scan", post(internet_scan))
        .route("/internet/operator", put(internet_operator))
        .route("/internet/sim/pin", post(internet_pin))
        // écritures LAN / pare-feu
        .route("/lan", put(lan_set))
        .route("/firewall", put(firewall_set))
        .route("/firewall/dmz", put(firewall_dmz))
        .route("/firewall/wan-access", put(firewall_wan))
        .route("/firewall/upnp", put(firewall_upnp))
        .route("/firewall/port-forward", post(port_forward_add))
        .route("/firewall/port-forward/:tag", delete(port_forward_delete))
        .route("/firewall/ip-filter", post(ip_filter_add))
        .route("/firewall/ip-filter/:tag", delete(ip_filter_delete))
        .route("/firewall/url-filter", put(url_filter_set))
        // écritures système
        .route("/system/time", put(system_time_set))
        .route("/system/account", put(system_account_set))
        .route("/system/language", put(system_language_set))
        .route("/system/power-saving", put(system_power_set))
        .route("/system/lcd", put(system_lcd_set))
        .route("/system/backup", post(system_backup))
        .route("/system/reboot", post(system_reboot))
        .route("/system/factory-reset", post(system_factory_reset))
        .route("/system/firmware/upload", post(firmware_upload))
        .route("/system/restore", post(restore_upload))
        // applications
        .route("/apps/sms/send", post(sms_send))
        .route("/apps/sms/drafts", post(sms_draft_save))
        .route("/apps/sms/drafts/:tag", delete(sms_draft_delete))
        .route("/apps/sms/:tag", delete(sms_delete))
        .route("/apps/sms/:tag/read", post(sms_read))
        .route("/apps/ussd/send", post(ussd_send))
        .route("/apps/ussd/cancel", post(ussd_cancel));

    let legacy = Router::new()
        .route("/api/health", get(health))
        .route("/api/overview", get(compat_overview))
        .route("/api/audit", get(compat_audit))
        .route("/api/info", get(system_info))
        .route("/api/wifi", get(compat_wifi))
        .route("/api/logout", post(logout));

    Router::new()
        .nest("/api/v1", api)
        .merge(legacy)
        .fallback_service(web)
        .with_state(App { inner })
}

pub async fn serve(cfg: Config) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(&cfg.bind).await?;
    serve_listener(cfg, listener).await
}

/// Sert l'API et l'interface web sur un listener déjà lié (utilisé par Tauri).
pub async fn serve_listener(cfg: Config, listener: tokio::net::TcpListener) -> Result<()> {
    let inner = Inner::new(cfg.clone())?;
    let app = router(inner);
    println!(
        "controller — passerelle routeur ({})",
        if cfg.demo { "démo" } else { "live" }
    );
    println!("  ➜  http://{}", cfg.bind);
    println!("  routeur : {} (utilisateur {})", cfg.host, cfg.user);
    println!(
        "  écritures : {}",
        if cfg.allow_write {
            "AUTORISÉES"
        } else {
            "désactivées (--allow-write)"
        }
    );
    if !cfg.bind.starts_with("127.0.0.1") && !cfg.bind.starts_with("localhost") {
        eprintln!(
            "⚠️  Le contrôleur écoute sur {}. Toute personne du réseau peut révéler/configurer \
             le routeur : réserve-le à 127.0.0.1.",
            cfg.bind
        );
    }
    axum::serve(listener, app).await?;
    Ok(())
}
