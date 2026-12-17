//! Mode démo : état complet simulé et écritures simulées.
//!
//! Les données sont assainies (IMEI/IMSI à zéro, MAC et clé Wi-Fi fictives).

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::encode_passwd;

const INFO: &str = include_str!("../../demo/info.json");
const WIFI: &str = include_str!("../../demo/wifi.json");
const CLIENTS: &str = include_str!("../../demo/clients.json");
const LAN: &str = include_str!("../../demo/lan.json");
const APN: &str = include_str!("../../demo/apn.json");
const STATUS: &str = include_str!("../../demo/status.json");
const FIREWALL: &str = include_str!("../../demo/firewall.json");
const ACCOUNT: &str = include_str!("../../demo/account.json");
const EXTRA: &str = include_str!("../../demo/extra.json");

pub fn initial() -> Result<Value> {
    Ok(json!({
        "info": serde_json::from_str::<Value>(INFO)?,
        "wifi": serde_json::from_str::<Value>(WIFI)?,
        "clients": serde_json::from_str::<Value>(CLIENTS)?,
        "lan": serde_json::from_str::<Value>(LAN)?,
        "apn": serde_json::from_str::<Value>(APN)?,
        "status": serde_json::from_str::<Value>(STATUS)?,
        "firewall": serde_json::from_str::<Value>(FIREWALL)?,
        "account": serde_json::from_str::<Value>(ACCOUNT)?,
        "extra": serde_json::from_str::<Value>(EXTRA)?,
    }))
}

pub fn key(state: &Value, key: &str) -> Value {
    let at = |ptr: &str| state.pointer(ptr).cloned().unwrap_or(Value::Null);
    match key {
        "info" => at("/info"),
        "wifi" => at("/wifi"),
        "clients" => at("/clients"),
        "lan" => at("/lan"),
        "apn" => at("/apn"),
        "status" => at("/status"),
        "firewall" => at("/firewall"),
        "account" => at("/account"),
        "time" => at("/extra/time"),
        "logs" => at("/extra/logs"),
        "firmware" => at("/extra/firmware"),
        "power" => at("/extra/power"),
        "lcd" => at("/extra/lcd"),
        "sms_inbox" => json!({ "sms_list": at("/extra/sms/inbox") }),
        "sms_drafts" => json!({ "sms_list": at("/extra/sms/drafts") }),
        "sms_capacity" => at("/extra/sms/capacity"),
        "ussd" => at("/extra/ussd"),
        "plmn" => json!({ "PLMN": at("/apn/apn/PLMN") }),
        "plmnlist" => json!({
            "plmn_state": "0",
            "plmnlist": at("/extra/plmn_list"),
        }),
        "portfwd" => at("/extra/portfwd"),
        "ipfilter" => at("/extra/ipfilter"),
        "urlfilter" => at("/firewall/URL_Filter"),
        "ping" => at("/extra/ping"),
        "tracert" => at("/extra/tracert"),
        "up5s" => at("/extra/up5s"),
        "password_status" => at("/extra/password_status"),
        _ => Value::Null,
    }
}

// ---------------------------------------------------------------------------
// Écritures simulées
// ---------------------------------------------------------------------------

fn merge(target: &mut Value, patch: &Value) {
    if let (Value::Object(dst), Value::Object(src)) = (&mut *target, patch) {
        for (k, v) in src {
            merge(dst.entry(k.clone()).or_insert(Value::Null), v);
        }
    } else if !patch.is_null() {
        *target = patch.clone();
    }
}

fn set(state: &mut Value, pointer: &str, value: Value) {
    if let Some(slot) = state.pointer_mut(pointer) {
        *slot = value;
    }
}

fn push(array: &mut Value, item: Value) {
    if let Some(list) = array.as_array_mut() {
        list.push(item);
    } else {
        *array = json!([item]);
    }
}

fn now_tag(prefix: &str) -> String {
    format!(
        "{prefix}{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    )
}

pub fn simulate(state: &mut Value, payload: &Value) -> Result<Value> {
    let cfg = payload.get("CfgType").and_then(Value::as_str).unwrap_or("");

    match cfg {
        "wifi_ap" => {
            if let Some(ap1) = payload.get("AP1").and_then(Value::as_object) {
                let target = state
                    .pointer_mut("/wifi/wifi/AP1")
                    .ok_or_else(|| anyhow::anyhow!("AP1 absent de l'état de démo"))?;
                for (k, v) in ap1 {
                    // La charge utile est déjà au format « fil » (valeurs encodées
                    // par l'appelant, comme le JavaScript du routeur).
                    merge(target, &json!({ k: v.clone() }));
                }
                if payload.pointer("/AP1/enable").is_some() {
                    let on = crate::snum(payload, "/AP1/enable");
                    set(state, "/wifi/wifi/WiFi/turn_on", json!(on));
                }
            }
        }
        "wifi_genkey" => {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let alphabet = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
            let key: String = (0..14)
                .map(|i| alphabet[((seed >> (i % 8)) as usize + i * 7) % alphabet.len()] as char)
                .collect();
            set(
                state,
                "/wifi/wifi/AP1/wpa_passphrase",
                json!(encode_passwd(&key)),
            );
            set(state, "/extra/last_generated_key", json!(key));
        }
        "mac_filter_list" => {
            let mode = payload.get("mode").cloned().unwrap_or(json!(0));
            set(state, "/extra/mac_mode", mode.clone());
            // Le firmware expose un tableau d'objets dont le premier porte `mode`.
            let filter = state
                .pointer_mut("/wifi/wifi/WiFi_2.4G_MAC_Filter")
                .ok_or_else(|| anyhow::anyhow!("WiFi_2.4G_MAC_Filter absent"))?;
            if let Some(first) = filter.get_mut(0) {
                set(first, "/mode", mode);
            } else {
                *filter = json!([{ "mode": mode }]);
            }
        }
        "WiFi_2.4G_MAC_Filter_List" => {
            let kind = crate::snum(payload, "/type");
            let filter = state
                .pointer_mut("/wifi/wifi/WiFi_2.4G_MAC_Filter")
                .ok_or_else(|| anyhow::anyhow!("WiFi_2.4G_MAC_Filter absent"))?;
            if filter.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                *filter = json!([{ "mode": "2" }]);
            }
            if kind == "add" {
                let key = crate::snum(payload, "/keyid0");
                let mac = crate::snum(payload, "/macaddr0").to_lowercase();
                if let Some(map) = filter.get_mut(0).and_then(Value::as_object_mut) {
                    map.insert(key, json!(mac));
                }
            } else if kind == "del" || kind == "delete" {
                let keys = crate::snum(payload, "/keyid");
                if let Some(first) = filter.get_mut(0) {
                    for key in keys.split(',') {
                        let key = key.trim();
                        if !key.is_empty() {
                            if let Some(map) = first.as_object_mut() {
                                map.remove(key);
                            }
                        }
                    }
                }
            }
        }
        "wps" => {
            if payload.get("enrollee_pin").is_some() {
                set(
                    state,
                    "/wifi/wifi/WPS/enrollee_pin",
                    payload["enrollee_pin"].clone(),
                );
            }
            if payload.get("use_pin_mode").is_some() {
                set(
                    state,
                    "/wifi/wifi/WPS/use_pin_mode",
                    payload["use_pin_mode"].clone(),
                );
            }
            if payload.get("enable").is_some() {
                set(state, "/wifi/wifi/WPS/enable", payload["enable"].clone());
            }
        }
        "wps_action" => {
            set(state, "/extra/wps_action", payload.clone());
            set(state, "/wifi/wps_run/wps_stop", json!("0"));
        }
        "apn" => {
            for (k, v) in payload.as_object().into_iter().flatten() {
                if k == "CfgType" || k == "authID" {
                    continue;
                }
                if k.starts_with("APN_") || k == "COMMON" || k == "PLMN" {
                    let target = state
                        .pointer_mut("/apn/apn")
                        .ok_or_else(|| anyhow::anyhow!("apn absent"))?;
                    merge(target, &json!({ k: v.clone() }));
                }
            }
        }
        "connect_btn" => {
            let connected = crate::snum(payload, "/connect") == "1";
            set(
                state,
                "/status/WiFi_STA",
                json!(if connected { "1" } else { "0" }),
            );
            set(state, "/extra/last_connect", payload.clone());
        }
        "reset_netstat" => {
            set(state, "/status/NWSTAT/bm_data_total", json!("0"));
            set(state, "/status/NWSTAT/data_used", json!("0"));
        }
        "plmn" => {
            if let Some(target) = state.pointer_mut("/apn/apn/PLMN") {
                merge(target, payload);
            }
        }
        "plmn_search" => {
            set(state, "/extra/plmn_scan", json!(now_tag("scan")));
        }
        "pin_action" => {
            set(state, "/extra/sim_pin", payload.clone());
        }
        "lan_setup" => {
            if let Some(target) = state.pointer_mut("/lan/lan") {
                let patch = json!({
                    "LAN": {
                        "ip4_addr": payload.get("ip4_addr").cloned().unwrap_or(json!("")),
                        "ip4_subnet_mask": payload.get("ip4_subnet_mask").cloned().unwrap_or(json!("24")),
                    },
                    "DHCP4S": {
                        "enable": payload.get("enable").cloned().unwrap_or(json!("1")),
                        "start_ip": payload.get("start_ip").cloned().unwrap_or(json!("")),
                        "num": payload.get("num").cloned().unwrap_or(json!("")),
                    }
                });
                merge(target, &patch);
            }
        }
        "set_apsta_onoff" => {
            let on = crate::snum(payload, "/apsta_turnon");
            set(state, "/wifi/wifi/WiFi/turn_on", json!(on));
            set(state, "/wifi/wifi/AP1/enable", json!(on));
            if payload.get("wifi_channel").is_some() {
                set(
                    state,
                    "/wifi/wifi/AP1/channel",
                    payload["wifi_channel"].clone(),
                );
            }
        }
        "reboot_reset" => {
            set(
                state,
                "/extra/reboot/last_action",
                payload.get("cmd").cloned().unwrap_or(json!("")),
            );
        }
        "backup" => {
            set(state, "/extra/backup", payload.clone());
        }
        "sms_action" => simulate_sms(state, payload),
        "do_ussd" => {
            let cmd = crate::snum(payload, "/cmd");
            if cmd == "send" {
                set(state, "/extra/ussd/state", json!("sent"));
                set(
                    state,
                    "/extra/ussd/response",
                    json!(format!(
                        "Réponse USSD simulée pour {}",
                        crate::snum(payload, "/code")
                    )),
                );
            } else {
                set(state, "/extra/ussd/state", json!("idle"));
                set(state, "/extra/ussd/response", json!(""));
            }
        }
        "set_urlfilter" => {
            let target = state
                .pointer_mut("/firewall/URL_Filter")
                .ok_or_else(|| anyhow::anyhow!("URL_Filter absent"))?;
            let mut patch = payload.clone();
            if let Some(map) = patch.as_object_mut() {
                map.remove("CfgType");
                map.remove("authID");
            }
            merge(target, &patch);
        }
        "set_ipfilter" => {
            let section = crate::snum(payload, "/sec_name");
            let target = state
                .pointer_mut("/extra/ipfilter")
                .ok_or_else(|| anyhow::anyhow!("ipfilter absent"))?;
            let mut patch = serde_json::Map::new();
            for (k, v) in payload.as_object().into_iter().flatten() {
                if !matches!(k.as_str(), "CfgType" | "authID" | "sec_name") {
                    patch.insert(k.clone(), v.clone());
                }
            }
            merge(target, &json!({ section: Value::Object(patch) }));
        }
        "PF_action" => {
            if crate::snum(payload, "/act") == "delete" {
                let sect = crate::snum(payload, "/sect");
                if let Some(map) = state
                    .pointer_mut("/extra/portfwd")
                    .and_then(Value::as_object_mut)
                {
                    map.remove(&sect);
                }
            }
        }
        "IPFli_action" => {
            if crate::snum(payload, "/act") == "delete" {
                let sect = crate::snum(payload, "/sect");
                if let Some(map) = state
                    .pointer_mut("/extra/ipfilter")
                    .and_then(Value::as_object_mut)
                {
                    map.remove(&sect);
                }
            }
        }
        "set_date" => {
            // Format attendu : "YYYY-MM-DD HH:MM:SS" (comme le firmware).
            let raw = crate::snum(payload, "/date");
            let mut date = raw.split_whitespace();
            let d = date.next().unwrap_or("");
            let t = date.next().unwrap_or("");
            let mut dp = d.split('-');
            let mut tp = t.split(':');
            let part = |s: Option<&str>| {
                let v = s.unwrap_or("0").trim().trim_start_matches('0');
                if v.is_empty() {
                    "0".to_string()
                } else {
                    v.to_string()
                }
            };
            let datetime = json!({
                "year": part(dp.next()),
                "month": part(dp.next()),
                "day": part(dp.next()),
                "hour": part(tp.next()),
                "minute": part(tp.next()),
                "second": part(tp.next()),
            });
            set(state, "/extra/time/datetime", datetime);
        }
        "pwr_manag" => {
            let mut patch = payload.clone();
            if let Some(map) = patch.as_object_mut() {
                map.remove("CfgType");
                map.remove("authID");
            }
            if let Some(target) = state.pointer_mut("/extra/power/PWRMGR") {
                merge(target, &patch);
            }
        }
        "lcd_status" => {
            let mut patch = payload.clone();
            if let Some(map) = patch.as_object_mut() {
                map.remove("CfgType");
                map.remove("authID");
            }
            if let Some(target) = state.pointer_mut("/extra/lcd/lcd_status") {
                merge(target, &patch);
            }
        }
        "password_status" => {
            if let Some(target) = state.pointer_mut("/extra/password_status") {
                merge(target, payload);
            }
        }
        "set_quicksetting" => {
            set(state, "/extra/quickset", payload.clone());
        }
        "wifi_genkey_done" | "get_wifi_genkey" => {}
        "" => {}
        other => {
            if payload.get("FileID").is_none() {
                bail!("écriture de démo non simulée : CfgType={other}");
            }
        }
    }

    // Écritures adressées par FileID (même format que le firmware).
    if let Some(file_id) = payload.get("FileID").and_then(Value::as_i64) {
        simulate_file(state, file_id, payload)?;
    }

    Ok(json!({ "cmd_status": "Success", "demo": true }))
}

fn simulate_file(state: &mut Value, file_id: i64, payload: &Value) -> Result<()> {
    match file_id {
        1 => {
            for (k, v) in payload.as_object().into_iter().flatten() {
                match k.as_str() {
                    "DEVICE" => {
                        if let Some(target) = state.pointer_mut("/account/DEVICE") {
                            merge(target, v);
                        }
                    }
                    "SNTP" => {
                        if let Some(target) = state.pointer_mut("/extra/time/SNTP") {
                            merge(target, v);
                        }
                    }
                    "PWRMGR" => {
                        if let Some(target) = state.pointer_mut("/extra/power/PWRMGR") {
                            merge(target, v);
                        }
                    }
                    "lcd_status" => {
                        if let Some(target) = state.pointer_mut("/extra/lcd/lcd_status") {
                            merge(target, v);
                        }
                    }
                    "password_status" => {
                        if let Some(target) = state.pointer_mut("/extra/password_status") {
                            merge(target, v);
                        }
                    }
                    "System_Log" | "WEBSVC" => {
                        if let Some(target) = state.pointer_mut("/extra/logs") {
                            merge(target, &json!({ k: v.clone() }));
                        }
                    }
                    _ => {}
                }
            }
        }
        3 => {
            let map = payload.as_object().into_iter().flatten();
            for (k, v) in map {
                match k.as_str() {
                    "Firewall_Enable" => set(
                        state,
                        "/firewall/Firewall/enable",
                        json!(crate::snum(payload, "/Firewall_Enable")),
                    ),
                    "Policy" => set(
                        state,
                        "/firewall/Firewall/policy",
                        json!(crate::snum(payload, "/Policy")),
                    ),
                    "DMZ" => {
                        if let Some(target) = state.pointer_mut("/firewall/DMZ") {
                            merge(target, v);
                        }
                    }
                    "WAN_ACCESS" => {
                        if let Some(target) = state.pointer_mut("/firewall/WAN_ACCESS") {
                            merge(target, v);
                        }
                    }
                    "Upnp" => {
                        if let Some(target) = state.pointer_mut("/firewall/Upnp") {
                            merge(target, v);
                        }
                    }
                    _ => {}
                }
            }
        }
        7 => {
            for (k, v) in payload.as_object().into_iter().flatten() {
                if k.starts_with("PF_") {
                    if let Some(target) = state.pointer_mut("/extra/portfwd") {
                        merge(target, &json!({ k: v.clone() }));
                    }
                }
            }
        }
        17 => {
            for (k, v) in payload.as_object().into_iter().flatten() {
                if k.starts_with("IPF_") {
                    if let Some(target) = state.pointer_mut("/extra/ipfilter") {
                        merge(target, &json!({ k: v.clone() }));
                    }
                }
            }
        }
        16 => {
            if let Some(target) = state.pointer_mut("/status/NWSTAT") {
                for (k, v) in payload.as_object().into_iter().flatten() {
                    if !matches!(k.as_str(), "FileID" | "authID" | "sect_name") {
                        merge(target, &json!({ k: v.clone() }));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn simulate_sms(state: &mut Value, payload: &Value) {
    let kind = crate::snum(payload, "/type");
    match kind.as_str() {
        "sms_send" => {
            let item = json!({
                "tag": now_tag("sent"),
                "phone": crate::snum(payload, "/phone_list"),
                "msg": crate::snum(payload, "/msg"),
                "time": "maintenant",
                "read": "1",
            });
            if let Some(list) = state.pointer_mut("/extra/sms/inbox") {
                push(list, item);
            }
        }
        "inbox" => {
            let cmd = crate::snum(payload, "/cmd");
            let tag = crate::snum(payload, "/tag");
            if let Some(sms) = state.pointer_mut("/extra/sms") {
                if cmd == "del" {
                    if let Some(list) = sms.get_mut("inbox").and_then(Value::as_array_mut) {
                        list.retain(|m| crate::snum(m, "/tag") != tag);
                    }
                } else if cmd == "set_read" {
                    if let Some(list) = sms.get_mut("inbox").and_then(Value::as_array_mut) {
                        for item in list {
                            if crate::snum(item, "/tag") == tag {
                                set(item, "/read", json!("1"));
                            }
                        }
                    }
                }
            }
        }
        "draft" => {
            let cmd = crate::snum(payload, "/cmd");
            let tag = crate::snum(payload, "/tag");
            if let Some(sms) = state.pointer_mut("/extra/sms") {
                if cmd == "add" {
                    let item = json!({
                        "tag": now_tag("draft"),
                        "phone": crate::snum(payload, "/phone_list"),
                        "msg": crate::snum(payload, "/msg"),
                        "time": "maintenant",
                    });
                    if let Some(list) = sms.get_mut("drafts") {
                        push(list, item);
                    }
                } else if cmd == "edit" {
                    if let Some(list) = sms.get_mut("drafts").and_then(Value::as_array_mut) {
                        for item in list {
                            if crate::snum(item, "/tag") == tag {
                                item["msg"] = payload.get("msg").cloned().unwrap_or(json!(""));
                                item["phone"] =
                                    payload.get("phone_list").cloned().unwrap_or(json!(""));
                            }
                        }
                    }
                } else if cmd == "del" {
                    if let Some(list) = sms.get_mut("drafts").and_then(Value::as_array_mut) {
                        list.retain(|m| crate::snum(m, "/tag") != tag);
                    }
                }
            }
        }
        _ => {}
    }
}
