//! Normalisation de l'état complet du routeur pour l'API du contrôleur.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::{decode_passwd, human_duration, mask, snum, uri_decode};

use super::txt;

// ---------------------------------------------------------------------------
// Vues par domaine
// ---------------------------------------------------------------------------

pub fn info_view(v: &Value, reveal: bool) -> Value {
    let id = |key: &str| {
        let raw = snum(v, key);
        if reveal {
            raw
        } else {
            mask(&raw, 4)
        }
    };
    json!({
        "model": txt(v, "/model_name"),
        "firmware": txt(v, "/fw_ver"),
        "revision": txt(v, "/revision_number"),
        "modem": txt(v, "/modem_ver"),
        "hardware": txt(v, "/hw_ver"),
        "mac_lan": txt(v, "/lan_mac"),
        "imei": id("/imei"),
        "imsi": id("/imsi"),
        "number": txt(v, "/my_number"),
        "serial": txt(v, "/fullsn"),
        "raw": mask_secrets(v),
    })
}

pub fn account_view(v: &Value) -> Value {
    json!({
        "username": txt(v, "/DEVICE/web_usrname"),
        "login_timeout": txt(v, "/DEVICE/login_timeout"),
        "language": txt(v, "/DEVICE/language"),
        "password": "***",
        "raw": mask_secrets(v),
    })
}

pub fn wifi_view(v: &Value, reveal: bool) -> Value {
    let clear = decode_passwd(snum(v, "/wifi/AP1/wpa_passphrase").as_str());
    json!({
        "ssid": uri_decode(&txt(v, "/wifi/AP1/ssid")),
        "enabled": txt(v, "/wifi/AP1/enable") == "1",
        "channel": txt(v, "/wifi/AP1/channel"),
        "hidden": txt(v, "/wifi/AP1/hidden") == "1",
        "security_code": txt(v, "/wifi/AP1/security"),
        "wpa_auth_code": txt(v, "/wifi/AP1/wpa_auth"),
        "max_sta": txt(v, "/wifi/AP1/max_sta"),
        "mode": txt(v, "/wifi/WiFi/ap_mode"),
        "wpa_passphrase": if reveal { json!(clear) } else { json!("***") },
        "password_masked": "*".repeat(clear.chars().count()),
        "wps": {
            "enabled": txt(v, "/wifi/WPS/enable") == "1",
            "pin": txt(v, "/wifi/WPS/enrollee_pin"),
            "raw": v.pointer("/wifi/WPS").cloned().unwrap_or(Value::Null),
        },
        "mac_filter": v.pointer("/wifi/WiFi_2.4G_MAC_Filter").cloned().unwrap_or(Value::Null),
        "raw": mask_secrets(v),
    })
}

pub fn clients_view(v: &Value) -> Value {
    let mut items = Vec::new();
    if let Some(list) = v.get("clilist").and_then(Value::as_array) {
        for c in list {
            let mac = snum(c, "/mac");
            if mac.is_empty() || mac == "-" {
                continue;
            }
            let seconds = snum(c, "/conntm");
            items.push(json!({
                "name": txt(c, "/hname"),
                "remark": txt(c, "/remark_name"),
                "ip": txt(c, "/ip"),
                "mac": mac,
                "connected_seconds": seconds.parse::<i64>().unwrap_or(0),
                "connected_human": human_duration(&seconds),
                "lease_minutes": txt(c, "/leasetm"),
            }));
        }
    }
    let count = v
        .get("client_num")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(items.len());
    json!({ "count": count, "items": items })
}

pub fn lan_view(v: &Value) -> Value {
    json!({
        "ip": txt(v, "/lan/LAN/ip4_addr"),
        "mask": txt(v, "/lan/LAN/ip4_subnet_mask"),
        "dhcp_enabled": txt(v, "/lan/DHCP4S/enable") == "1",
        "start_ip": txt(v, "/lan/DHCP4S/start_ip"),
        "pool_size": txt(v, "/lan/DHCP4S/num"),
        "lease_seconds": txt(v, "/lan/DHCP4S/inflease"),
        "lease_human": human_duration(&snum(v, "/lan/DHCP4S/inflease")),
        "raw": v.clone(),
    })
}

pub fn status_view(v: &Value) -> Value {
    json!({
        "wifi_sta": txt(v, "/WiFi_STA"),
        "quota_enabled": txt(v, "/NWSTAT/enable") == "1",
        "quota_limit_mb": txt(v, "/NWSTAT/quota_limit"),
        "block_onlimit": txt(v, "/NWSTAT/block_onlimit"),
        "sim_type": txt(v, "/NWSTAT/bm_sim_type"),
        "data_total_mb": txt(v, "/NWSTAT/bm_data_total"),
        "raw": v.clone(),
    })
}

pub fn firewall_view(v: &Value) -> Value {
    json!({
        "enabled": txt(v, "/Firewall/enable") == "1",
        "policy": txt(v, "/Firewall/policy"),
        "vpn_pt": txt(v, "/Firewall/vpn_pt"),
        "dmz_enabled": txt(v, "/DMZ/enable") == "1",
        "dmz_ip": txt(v, "/DMZ/ip"),
        "wan_v4": txt(v, "/WAN_ACCESS/v4_allow"),
        "wan_v6": txt(v, "/WAN_ACCESS/v6_allow"),
        "admin_port": txt(v, "/WAN_ACCESS/port"),
        "upnp_code": txt(v, "/Upnp/enable"),
        "nat_type": txt(v, "/bm_natType"),
        "url_filter": v.pointer("/URL_Filter").cloned().unwrap_or(Value::Null),
        "raw": v.clone(),
    })
}

pub fn apn_view(v: &Value) -> Value {
    let mut profiles = Vec::new();
    if let Some(apn) = v.get("apn").and_then(Value::as_object) {
        let mut keys: Vec<&String> = apn.keys().filter(|k| k.starts_with("APN_")).collect();
        keys.sort();
        for k in keys {
            let c = &apn[k];
            profiles.push(json!({
                "name": k,
                "apn": uri_decode(&txt(c, "/apn")),
                "username": uri_decode(&txt(c, "/uname")),
                "auth": txt(c, "/auth"),
                "type": txt(c, "/type"),
                "pdp_type": txt(c, "/pdp_type"),
                "raw": mask_secrets(c),
            }));
        }
    }
    // COMMON est renvoyé sous forme de chaînes, comme le firmware, même après
    // une écriture où l'interface a envoyé des booléens.
    let common = v
        .pointer("/apn/COMMON")
        .map(|c| {
            let mut out = serde_json::Map::new();
            if let Some(map) = c.as_object() {
                for (k, val) in map {
                    out.insert(k.clone(), json!(as_text(val)));
                }
            }
            Value::Object(out)
        })
        .unwrap_or(Value::Null);
    json!({
        "profiles": profiles,
        "common": common,
        "plmn": v.pointer("/apn/PLMN").cloned().unwrap_or(Value::Null),
        "modem": v.pointer("/modem/INFO").cloned().unwrap_or(Value::Null),
        "raw": mask_secrets(v),
    })
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "1".into()
            } else {
                "0".into()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn sms_view(inbox: &Value, drafts: &Value, capacity: &Value) -> Value {
    json!({
        "inbox": inbox.get("sms_list").or_else(|| inbox.get("inbox")).cloned().unwrap_or_else(|| inbox.clone()),
        "drafts": drafts.get("sms_list").or_else(|| drafts.get("drafts")).cloned().unwrap_or_else(|| drafts.clone()),
        "capacity": capacity.clone(),
        "raw_inbox": inbox.clone(),
        "raw_drafts": drafts.clone(),
    })
}

// ---------------------------------------------------------------------------
// Assemblage de l'objet complet
// ---------------------------------------------------------------------------

pub fn assemble(meta: Value, b: &BTreeMap<String, Value>, reveal: bool) -> Value {
    let empty = Value::Null;
    let get = |k: &str| b.get(k).unwrap_or(&empty);

    let info = info_view(get("info"), reveal);
    let wifi = wifi_view(get("wifi"), reveal);
    let clients = clients_view(get("clients"));
    let lan = lan_view(get("lan"));
    let status = status_view(get("status"));
    let firewall = firewall_view(get("firewall"));
    let apn = apn_view(get("apn"));
    let account = account_view(get("account"));
    let sms = sms_view(get("sms_inbox"), get("sms_drafts"), get("sms_capacity"));

    let mut system = json!({
        "info": info,
        "account": account,
        "time": get("time"),
        "firmware": get("firmware"),
        "power": get("power"),
        "lcd": get("lcd"),
        "logs": get("logs"),
    });

    // Champs de commodité pour l'interface.
    system["uptime"] = get("up5s")
        .pointer("/uptime")
        .cloned()
        .unwrap_or(Value::Null);

    json!({
        "meta": meta,
        "system": system,
        "wifi": {
            "config": wifi,
            "clients": clients,
            "wps": get("wifi").pointer("/wifi/WPS").cloned().unwrap_or(Value::Null),
        },
        "internet": {
            "status": status,
            "apn": apn,
            "sim": get("apn").pointer("/modem/INFO").cloned().unwrap_or(Value::Null),
            "operators": get("plmn"),
            "operator_list": get("plmnlist"),
        },
        "lan": {
            "config": lan,
            "leases": clients_view(get("clients")),
        },
        "firewall": {
            "config": firewall,
            "url_filter": get("firewall").pointer("/URL_Filter").cloned()
                .or_else(|| get("urlfilter").pointer("/URL_Filter").cloned())
                .unwrap_or(Value::Null),
            "port_forward": get("portfwd"),
            "ip_filter": get("ipfilter"),
        },
        "applications": {
            "sms": sms,
            "ussd": get("ussd"),
            "diagnostics": {
                "ping": get("ping"),
                "traceroute": get("tracert"),
            },
        },
        "audit": audit(b),
    })
}

// ---------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------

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

fn year_from_modem(modem: &str) -> Option<i32> {
    modem
        .rsplit('_')
        .next()
        .filter(|d| d.len() == 6)
        .and_then(|d| d[0..2].parse::<i32>().ok())
        .map(|y| 2000 + y)
}

pub fn audit(b: &BTreeMap<String, Value>) -> Value {
    let empty = Value::Null;
    let info = b.get("info").unwrap_or(&empty);
    let wifi = b.get("wifi").unwrap_or(&empty);
    let firewall = b.get("firewall").unwrap_or(&empty);
    let account = b.get("account").unwrap_or(&empty);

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
        "Identifiants et cookies circulent en clair : un attaquant sur le même Wi-Fi peut les intercepter."
            .into(),
        "Active HTTPS si le firmware le propose ; sinon évite l'admin sur un réseau non maîtrisé.",
    );

    let stored = snum(account, "/DEVICE/web_passwd");
    let clear = decode_passwd(&stored);
    let length = clear.chars().count();
    let weak = length > 0
        && (length < 10
            || clear.chars().all(|c| c.is_ascii_digit())
            || COMMON_PASSWORDS.contains(&clear.to_lowercase().as_str()));
    if weak {
        add(
            "eleve",
            "Mot de passe administrateur faible",
            format!(
                "Longueur {length}, {}. Un mot de passe court ou numérique se devine ou se force facilement.",
                if clear.chars().all(|c| c.is_ascii_digit()) {
                    "chiffres uniquement"
                } else {
                    "mot courant"
                }
            ),
            "Choisis une phrase de passe d'au moins 12 caractères, unique.",
        );
    }

    if snum(wifi, "/wifi/WPS/enable") == "1" {
        add(
            "eleve",
            "WPS activé",
            "Le PIN WPS est vulnérable au brute force et au Pixie Dust.".into(),
            "Désactive WPS si tu ne l'utilises pas.",
        );
    }

    let modem = snum(info, "/modem_ver");
    if let Some(year) = year_from_modem(&modem) {
        if year <= 2023 {
            add(
                "moyen",
                "Firmware ancien",
                format!("Daté de {year} ({modem}) : des CVE publiques existent souvent."),
                "Vérifie les mises à jour chez D-Link.",
            );
        }
    }

    let v4 = snum(firewall, "/WAN_ACCESS/v4_allow");
    if !matches!(v4.as_str(), "0" | "" | "-") {
        add(
            "critique",
            "Administration accessible depuis Internet",
            "L'interface d'admin répond sur le WAN.".into(),
            "Désactive immédiatement l'accès distant (WAN access).",
        );
    }

    if snum(firewall, "/DMZ/enable") == "1" {
        add(
            "eleve",
            "DMZ activée",
            "Un hôte est exposé sans filtrage.".into(),
            "Désactive la DMZ sauf besoin précis.",
        );
    }

    if snum(firewall, "/Upnp/enable") == "2" {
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
    let grade = match score {
        90..=100 => "A",
        75..=89 => "B",
        60..=74 => "C",
        40..=59 => "D",
        _ => "E",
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

/// Masque les champs sensibles d'un objet brut avant exposition.
pub fn mask_secrets(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let lower = k.to_lowercase();
                let secret = lower.contains("passwd")
                    || lower.contains("password")
                    || lower.contains("wpa_passphrase")
                    || lower.contains("wep_key")
                    || lower.contains("puk")
                    || lower == "pin_code"
                    || lower == "new_pin";
                out.insert(
                    k.clone(),
                    if secret && !val.is_null() {
                        json!("***")
                    } else {
                        mask_secrets(val)
                    },
                );
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(mask_secrets).collect()),
        other => other.clone(),
    }
}
