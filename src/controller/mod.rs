//! `controller` — passerelle unique vers le site du fabricant.
//!
//! Le contrôleur possède la seule session administrateur du routeur et expose
//! une API HTTP/JSON stable. Les interfaces (web, CLI, clients multilingues) ne
//! parlent jamais directement au routeur : elles passent par lui.

pub mod api;
pub mod demo;
pub mod model;
pub mod profiles;

use std::collections::{BTreeMap, HashMap};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

use crate::{s, snum, Router as Dlink};

pub const CACHE_TTL: Duration = Duration::from_secs(5);
pub const CONFIRM_TTL: Duration = Duration::from_secs(120);

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub user: String,
    pub password: String,
    pub demo: bool,
    pub allow_write: bool,
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub bind: String,
}

// ---------------------------------------------------------------------------
// État interne
// ---------------------------------------------------------------------------

pub struct Inner {
    cfg: RwLock<Config>,
    pub writes_permitted: bool,
    profiles: Mutex<profiles::Store>,
    session: Mutex<Session>,
    demo_state: Mutex<Value>,
    confirms: Mutex<HashMap<String, (String, Instant)>>,
    journal_lock: Mutex<()>,
}

struct Session {
    router: Option<Dlink>,
    cache: HashMap<String, (Instant, Value)>,
}

impl Inner {
    pub fn new(cfg: Config) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&cfg.data_dir)
            .with_context(|| format!("création de {}", cfg.data_dir.display()))?;
        let demo_state = if cfg.demo {
            demo::initial()?
        } else {
            Value::Null
        };
        let store = profiles::load_or_init(&cfg)?;
        let writes_permitted = cfg.allow_write;
        Ok(Arc::new(Self {
            cfg: RwLock::new(cfg),
            writes_permitted,
            profiles: Mutex::new(store),
            session: Mutex::new(Session {
                router: None,
                cache: HashMap::new(),
            }),
            demo_state: Mutex::new(demo_state),
            confirms: Mutex::new(HashMap::new()),
            journal_lock: Mutex::new(()),
        }))
    }

    /// Copie de la configuration active (le routeur courant peut changer).
    pub fn cfg(&self) -> Config {
        self.cfg
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Change de routeur actif : met à jour la config, vide la session et le cache.
    pub fn apply_profile(&self, profile: &profiles::Profile) -> Result<()> {
        let mut cfg = self.cfg.write().map_err(|_| anyhow!("verrou config"))?;
        cfg.host = profile.host.clone();
        cfg.user = profile.user.clone();
        cfg.password = profile.password.clone();
        cfg.demo = profile.demo;
        cfg.allow_write = self.writes_permitted && profile.allow_write;
        drop(cfg);

        if let Ok(mut st) = self.session.lock() {
            st.router = None;
            st.cache.clear();
        }
        if let Ok(mut c) = self.confirms.lock() {
            c.clear();
        }
        if profile.demo {
            let fresh = demo::initial()?;
            if let Ok(mut d) = self.demo_state.lock() {
                *d = fresh;
            }
        }
        Ok(())
    }

    pub fn mode(&self) -> &'static str {
        if self.cfg().demo {
            "demo"
        } else {
            "live"
        }
    }

    pub fn meta(&self) -> Value {
        json!({
            "mode": self.mode(),
            "host": self.cfg().host,
            "user": self.cfg().user,
            "allow_write": self.cfg().allow_write,
            "writes_permitted": self.writes_permitted,
            "api": "controller/1",
            "generated_at": now_epoch(),
        })
    }

    pub fn login(&self) -> Result<()> {
        if self.cfg().demo {
            return Ok(());
        }
        let mut st = self
            .session
            .lock()
            .map_err(|_| anyhow!("verrou de session"))?;
        let mut router = Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
        router.login()?;
        st.router = Some(router);
        st.cache.clear();
        Ok(())
    }

    pub fn logout(&self) {
        if let Ok(mut st) = self.session.lock() {
            if let Some(mut r) = st.router.take() {
                r.logout();
            }
            st.cache.clear();
        }
        self.journal("session.logout", &json!({}));
    }

    // -- Lecture ------------------------------------------------------------

    fn query_for(key: &str) -> Option<&'static str> {
        Some(match key {
            "info" => "DynUpdate=about_sys",
            "wifi" => "CfgType=get_wifi_cfg",
            "clients" => "CfgType=get_client_list",
            "lan" => "CfgType=get_cfg&filetype=lan",
            "apn" => "CfgType=get_apn_cfg",
            "status" => "FileID=16&sect_name=NWSTAT",
            "firewall" => "FileID=3",
            "account" => "FileID=1&sect_name=DEVICE",
            "time" => "FileID=1&sect_name=SNTP",
            "logs" => "FileID=1&sect_name=System_Log",
            "firmware" => "DynUpdate=fw_info",
            "power" => "FileID=1&sect_name=PWRMGR",
            "lcd" => "FileID=1&sect_name=lcd_status",
            "sms_inbox" => "CfgType=sms_action&cont=inbox&index=0",
            "sms_drafts" => "CfgType=sms_action&cont=draft&index=0",
            "sms_capacity" => "CfgType=sms_action&simsms_capacity",
            "ussd" => "DynUpdate=get_ussd_state",
            "plmn" => "CfgType=get_plmn_cfg",
            "plmnlist" => "DynUpdate=get_plmnsrch_list",
            "portfwd" => "FileID=7",
            "ipfilter" => "FileID=17",
            "urlfilter" => "FileID=3",
            "ping" => "DynUpdate=ping_res",
            "tracert" => "DynUpdate=tracert_res",
            "up5s" => "DynUpdate=up_5s",
            "password_status" => "FileID=1&sect_name=password_status",
            _ => return None,
        })
    }

    pub fn read(&self, key: &str) -> Result<Value> {
        if self.cfg().demo {
            let st = self.demo_state.lock().map_err(|_| anyhow!("verrou démo"))?;
            return Ok(demo::key(&st, key));
        }

        let query =
            Self::query_for(key).ok_or_else(|| anyhow!("clé de lecture inconnue : {key}"))?;
        let mut st = self
            .session
            .lock()
            .map_err(|_| anyhow!("verrou de session"))?;

        if let Some((t, v)) = st.cache.get(key) {
            if t.elapsed() < CACHE_TTL {
                return Ok(v.clone());
            }
        }

        if st
            .router
            .as_ref()
            .map(|r| r.needs_relogin())
            .unwrap_or(true)
        {
            let mut r = Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
            r.login()?;
            st.router = Some(r);
        }

        let first = st.router.as_ref().unwrap().get(query);
        let value = match first {
            Ok(v) => v,
            Err(e) if e.to_string().contains("401") => {
                let mut r = Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
                r.login()?;
                let v = r.get(query)?;
                st.router = Some(r);
                v
            }
            Err(e) => return Err(e),
        };

        st.cache
            .insert(key.to_string(), (Instant::now(), value.clone()));
        Ok(value)
    }

    /// Lit un ensemble de clés sans échouer si l'une d'elles manque.
    /// Si le routeur est injoignable, on cesse les tentatives après la première
    /// erreur réseau pour ne pas multiplier les délais d'attente.
    pub fn bundle(&self) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        let mut offline: Option<String> = None;
        for key in [
            "info",
            "wifi",
            "clients",
            "lan",
            "apn",
            "status",
            "firewall",
            "account",
            "time",
            "logs",
            "firmware",
            "power",
            "lcd",
            "sms_inbox",
            "sms_drafts",
            "sms_capacity",
            "ussd",
            "plmn",
            "portfwd",
            "ipfilter",
            "urlfilter",
            "ping",
            "tracert",
            "plmnlist",
        ] {
            if let Some(err) = &offline {
                out.insert(key.to_string(), json!({ "error": err }));
                continue;
            }
            match self.read(key) {
                Ok(v) => {
                    out.insert(key.to_string(), v);
                }
                Err(e) => {
                    let message = e.to_string();
                    if message.contains("réseau")
                        || message.contains("session")
                        || message.contains("injoignable")
                    {
                        offline = Some(message.clone());
                    }
                    out.insert(key.to_string(), json!({ "error": message }));
                }
            }
        }
        out
    }

    pub fn snapshot(&self, reveal: bool) -> Value {
        let bundle = self.bundle();
        model::assemble(self.meta(), &bundle, reveal)
    }

    pub fn audit(&self) -> Value {
        let bundle = self.bundle();
        model::audit(&bundle)
    }

    // -- Écriture -----------------------------------------------------------

    pub fn write(&self, payload: &Value) -> Result<Value> {
        if !self.cfg().allow_write {
            bail!("écritures désactivées : relance le contrôleur avec --allow-write");
        }
        if payload.get("CfgType").is_none() && payload.get("FileID").is_none() {
            bail!("charge utile refusée : CfgType ou FileID requis");
        }

        let result = if self.cfg().demo {
            let mut st = self.demo_state.lock().map_err(|_| anyhow!("verrou démo"))?;
            demo::simulate(&mut st, payload)
        } else {
            let mut st = self
                .session
                .lock()
                .map_err(|_| anyhow!("verrou de session"))?;
            if st
                .router
                .as_ref()
                .map(|r| r.needs_relogin())
                .unwrap_or(true)
            {
                let mut r = Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
                r.login()?;
                st.router = Some(r);
            }
            match st.router.as_mut().unwrap().post_web(payload) {
                Ok(v) => Ok(v),
                Err(e) if e.to_string().contains("401") => {
                    let mut r =
                        Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
                    r.login()?;
                    let v = r.post_web(payload)?;
                    st.router = Some(r);
                    Ok(v)
                }
                Err(e) => Err(e),
            }
        };

        if let Ok(mut st) = self.session.lock() {
            st.cache.clear();
        }

        let action = payload
            .get("CfgType")
            .and_then(Value::as_str)
            .map(|c| format!("write.{c}"))
            .unwrap_or_else(|| format!("write.FileID.{}", snum(payload, "/FileID")));
        match &result {
            Ok(v) => self.journal(&action, &json!({ "payload": payload, "result": v })),
            Err(e) => self.journal(
                &action,
                &json!({ "payload": payload, "error": e.to_string() }),
            ),
        }
        result
    }

    /// Bloque une adresse MAC : ajoute une entrée en liste noire et active le
    /// filtrage MAC. Idempotent si l'adresse est déjà bloquée.
    pub fn block_mac(&self, mac: &str) -> Result<Value> {
        let mac = mac.trim().to_lowercase();
        if !valid_mac(&mac) {
            bail!("adresse MAC invalide (format attendu : aa:bb:cc:dd:ee:ff)");
        }
        let wifi = self.read("wifi")?;
        let entries = mac_filter_entries(&wifi);
        if let Some((key, _)) = entries
            .iter()
            .find(|(k, m)| k.starts_with("x_mac") && m.eq_ignore_ascii_case(&mac))
        {
            self.write(&json!({ "CfgType": "mac_filter_list", "mode": 2 }))?;
            return Ok(json!({ "key": key, "mac": mac, "mode": 2, "already": true }));
        }
        let key = next_mac_key(&entries, "x_mac");
        self.write(&json!({
            "CfgType": "WiFi_2.4G_MAC_Filter_List",
            "type": "add",
            "num": 1,
            "keyid0": key,
            "macaddr0": mac,
        }))?;
        self.write(&json!({ "CfgType": "mac_filter_list", "mode": 2 }))?;
        Ok(json!({ "key": key, "mac": mac, "mode": 2, "already": false }))
    }

    /// Retire une adresse MAC de la liste noire. Si la liste devient vide, le
    /// filtrage MAC est désactivé.
    pub fn unblock_mac(&self, mac: &str) -> Result<Value> {
        let mac = mac.trim().to_lowercase();
        let wifi = self.read("wifi")?;
        let keys: Vec<String> = mac_filter_entries(&wifi)
            .into_iter()
            .filter(|(k, m)| k.starts_with("x_mac") && m.eq_ignore_ascii_case(&mac))
            .map(|(k, _)| k)
            .collect();
        if keys.is_empty() {
            bail!("cette adresse n'est pas dans la liste noire");
        }
        self.write(&json!({
            "CfgType": "WiFi_2.4G_MAC_Filter_List",
            "type": "del",
            "keyid": keys.join(","),
        }))?;
        let wifi = self.read("wifi")?;
        if mac_filter_entries(&wifi).is_empty() {
            let _ = self.write(&json!({ "CfgType": "mac_filter_list", "mode": 0 }));
        }
        Ok(json!({ "removed": keys, "mac": mac }))
    }

    /// Envoie un fichier brut (firmware / configuration) via `/webupload.cgi`.
    pub fn post_bytes(&self, path: &str, content_type: &str, body: &[u8]) -> Result<Value> {
        if !self.cfg().allow_write {
            bail!("écritures désactivées : relance le contrôleur avec --allow-write");
        }
        if self.cfg().demo {
            return Ok(json!({ "cmd_status": "Success", "demo": true }));
        }

        let mut st = self
            .session
            .lock()
            .map_err(|_| anyhow!("verrou de session"))?;
        if st
            .router
            .as_ref()
            .map(|r| r.needs_relogin())
            .unwrap_or(true)
        {
            let mut r = Dlink::new(&self.cfg().host, &self.cfg().user, &self.cfg().password);
            r.login()?;
            st.router = Some(r);
        }
        let result = st
            .router
            .as_ref()
            .unwrap()
            .post_bytes(path, content_type, body);
        st.cache.clear();
        result
    }

    // -- Confirmations / journal -------------------------------------------
    pub fn prepare_confirm(&self, action: &str, warning: &str) -> Value {
        let token = format!(
            "{:x}",
            md5::compute(format!("{}:{}:{}", action, now_epoch(), now_millis()))
        );
        if let Ok(mut map) = self.confirms.lock() {
            map.retain(|_, (_, t)| t.elapsed() < CONFIRM_TTL);
            map.insert(token.clone(), (action.to_string(), Instant::now()));
        }
        json!({
            "confirm_token": token,
            "action": action,
            "warning": warning,
            "expires_in_seconds": CONFIRM_TTL.as_secs(),
        })
    }

    pub fn consume_confirm(&self, action: &str, token: &str) -> Result<()> {
        let mut map = self
            .confirms
            .lock()
            .map_err(|_| anyhow!("verrou confirmations"))?;
        match map.remove(token) {
            Some((stored, at)) if stored == action && at.elapsed() < CONFIRM_TTL => Ok(()),
            _ => bail!("confirmation invalide, expirée ou déjà utilisée"),
        }
    }

    pub fn journal(&self, action: &str, detail: &Value) {
        let entry = json!({
            "ts": now_epoch(),
            "action": action,
            "detail": redact(detail),
        });
        let path = self.cfg().data_dir.join("controller-audit.log");
        if let Ok(_guard) = self.journal_lock.lock() {
            if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(fh, "{}", entry);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Utilitaires
// ---------------------------------------------------------------------------

pub fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Retire les secrets avant de les écrire dans le journal.
pub fn redact(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let lower = k.to_lowercase();
                let secret = lower.contains("pass")
                    || lower.contains("pin")
                    || lower.contains("secret")
                    || lower.contains("wep_key")
                    || lower == "keyword";
                out.insert(
                    k.clone(),
                    if secret && !v.is_null() {
                        json!("***")
                    } else {
                        redact(v)
                    },
                );
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact).collect()),
        other => other.clone(),
    }
}

/// Petit utilitaire de lecture de champs JSON.
pub fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

pub fn as_i64(v: &Value, key: &str, default: i64) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(default),
        Some(Value::String(s)) => s.parse().unwrap_or(default),
        Some(Value::Bool(b)) => *b as i64,
        _ => default,
    }
}

pub fn as_bool(v: &Value, key: &str, default: bool) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.as_str(), "1" | "true" | "on" | "yes"),
        _ => default,
    }
}

pub fn as_str(v: &Value, key: &str, default: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => default.to_string(),
    }
}

/// Utilisé par les normaliseurs : valeur texte d'un pointeur JSON.
pub fn txt(v: &Value, pointer: &str) -> String {
    let value = snum(v, pointer);
    if value == "-" {
        s(v, pointer).to_string()
    } else {
        value
    }
}

// ---------------------------------------------------------------------------
// Filtre MAC : helpers de blocage
// ---------------------------------------------------------------------------

fn valid_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split([':', '-']).collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn mac_filter_entries(wifi: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(list) = wifi
        .pointer("/wifi/WiFi_2.4G_MAC_Filter")
        .and_then(Value::as_array)
    {
        for item in list {
            if let Some(map) = item.as_object() {
                for (k, v) in map {
                    if k.starts_with("x_mac") || k.starts_with("o_mac") {
                        out.push((k.clone(), v.as_str().unwrap_or("").to_lowercase()));
                    }
                }
            }
        }
    }
    out
}

fn next_mac_key(entries: &[(String, String)], prefix: &str) -> String {
    let mut max = 0i64;
    for (key, _) in entries {
        if let Some(rest) = key.strip_prefix(prefix) {
            if let Ok(n) = rest.parse::<i64>() {
                max = max.max(n);
            }
        }
    }
    format!("{prefix}{}", max + 1)
}
