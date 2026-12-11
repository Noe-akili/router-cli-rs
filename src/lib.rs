//! Bibliothèque partagée : client du routeur D-Link DWR-932C.
//!
//! Reproduit le protocole de l'interface web :
//!   1. POST /login.cgi  { uname, passwd = md5(mot_de_passe) }
//!   2. cookie de session qSessId
//!   3. cookies DWRLOGGEDID / DWRLOGGEDUSER / DWRLOGGEDTIMEOUT
//!   4. GET /data.ria?... pour lire les données

use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::time::{Duration, Instant};

pub mod controller;

pub const DEFAULT_HOST: &str = "192.168.0.1";
pub const DEFAULT_USER: &str = "admin";
pub const TIMEOUT_SECS: u64 = 8;

pub struct Router {
    pub host: String,
    pub user: String,
    pub password: String,
    agent: ureq::Agent,
    sid: Option<String>,
    remain: u64,
    login_at: Option<Instant>,
}

impl Router {
    pub fn new(host: &str, user: &str, password: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(TIMEOUT_SECS))
            .build();
        Self {
            host: host.to_string(),
            user: user.to_string(),
            password: password.to_string(),
            agent,
            sid: None,
            remain: 300,
            login_at: None,
        }
    }

    fn base(&self) -> String {
        format!("http://{}", self.host)
    }

    /// Vrai si la session doit être renouvelée avant la prochaine requête.
    pub fn needs_relogin(&self) -> bool {
        match self.login_at {
            None => true,
            Some(t) => {
                let limit = self.remain.saturating_sub(60).max(30);
                t.elapsed().as_secs() >= limit
            }
        }
    }

    /// Reproduit le login du navigateur (MD5 + cookies DWRLOGGED*).
    pub fn login(&mut self) -> Result<()> {
        let digest = format!("{:x}", md5::compute(self.password.as_bytes()));
        let url = format!("{}/login.cgi", self.base());

        let resp = self
            .agent
            .post(&url)
            .send_form(&[("uname", self.user.as_str()), ("passwd", digest.as_str())])
            .map_err(|e| match e {
                ureq::Error::Status(code, _) => anyhow::anyhow!("login refusé (HTTP {code})"),
                other => anyhow::anyhow!(
                    "impossible de joindre {} : {other}\n\
                     Es-tu bien connecté au Wi-Fi du routeur ?",
                    self.host
                ),
            })?;

        if resp.status() != 200 {
            bail!("login refusé (HTTP {})", resp.status());
        }

        let sid = resp
            .header("set-cookie")
            .and_then(extract_sid)
            .context("pas de cookie de session qSessId en retour")?;

        let body = resp.into_string().context("réponse de login illisible")?;
        let data: Value = serde_json::from_str(&body).context("login : JSON invalide")?;
        if data.get("login_fail").is_some() {
            bail!("identifiants refusés par le routeur");
        }
        if let Some(remain) = data.get("remain").and_then(Value::as_u64) {
            self.remain = remain;
        }
        self.sid = Some(sid);
        self.login_at = Some(Instant::now());
        Ok(())
    }

    pub fn logout(&mut self) {
        if let Some(sid) = &self.sid {
            let url = format!("{}/login.cgi", self.base());
            let body = serde_json::json!({ "logout": sid }).to_string();
            let _ = self
                .agent
                .post(&url)
                .set("Content-Type", "application/x-www-form-urlencoded")
                .send_string(&body);
        }
        self.sid = None;
        self.login_at = None;
    }

    fn cookie_header(&self) -> Result<String> {
        let sid = self.sid.as_ref().context("session absente")?;
        Ok(format!(
            "qSessId={sid}; DWRLOGGEDID={sid}; DWRLOGGEDUSER={}; DWRLOGGEDTIMEOUT={}",
            self.user, self.remain
        ))
    }

    /// GET /data.ria?<query> avec la session complète.
    pub fn get(&self, query: &str) -> Result<Value> {
        let body = self.get_text(query)?;
        serde_json::from_str(&body).with_context(|| format!("JSON invalide sur {query}"))
    }

    /// GET /data.ria?<query> en conservant la réponse brute (ex. `token=1`).
    pub fn get_text(&self, query: &str) -> Result<String> {
        let url = format!("{}/data.ria?{}", self.base(), query);
        let cookie = self.cookie_header()?;

        match self.agent.get(&url).set("Cookie", &cookie).call() {
            Ok(resp) => resp.into_string().context("réponse illisible"),
            Err(ureq::Error::Status(401, _)) => {
                bail!("session expirée ou refusée (401) — relance la commande")
            }
            Err(ureq::Error::Status(code, _)) => bail!("HTTP {code} sur {query}"),
            Err(e) => bail!("erreur réseau sur {query} : {e}"),
        }
    }

    /// Récupère l'`authID` exigé par `/webpost.cgi` (comme `cpApi_get_authId`).
    pub fn auth_id(&self) -> Result<String> {
        Ok(self.get_text("token=1")?.trim().to_string())
    }

    /// POST /webpost.cgi avec l'`authID` frais, comme le JavaScript du routeur.
    /// Réessaie une fois après re-login si la session a expiré.
    pub fn post_web(&mut self, payload: &Value) -> Result<Value> {
        match self.post_web_once(payload) {
            Err(e) if e.to_string().contains("401") => {
                self.login()?;
                self.post_web_once(payload)
            }
            other => other,
        }
    }

    fn post_web_once(&self, payload: &Value) -> Result<Value> {
        let token = self.auth_id()?;
        let mut object = match payload {
            Value::Object(map) => map.clone(),
            _ => bail!("charge utile webpost invalide (objet JSON attendu)"),
        };
        object.insert("authID".to_string(), Value::String(token));
        self.post_json("/webpost.cgi", &Value::Object(object))
    }

    /// POST JSON générique (webpost.cgi, webupload.cgi…).
    pub fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{}{}", self.base(), path);
        let cookie = self.cookie_header()?;
        let payload = body.to_string();

        match self
            .agent
            .post(&url)
            .set("Cookie", &cookie)
            .set("Content-Type", "application/json")
            .send_string(&payload)
        {
            Ok(resp) => {
                let text = resp.into_string().context("réponse illisible")?;
                if text.trim().is_empty() {
                    return Ok(serde_json::json!({ "cmd_status": "Success" }));
                }
                serde_json::from_str(&text).with_context(|| {
                    format!(
                        "JSON invalide sur {path} : {}",
                        &text[..text.len().min(160)]
                    )
                })
            }
            Err(ureq::Error::Status(401, _)) => {
                bail!("session expirée ou refusée (401) — relance la commande")
            }
            Err(ureq::Error::Status(code, _)) => bail!("HTTP {code} sur {path}"),
            Err(e) => bail!("erreur réseau sur {path} : {e}"),
        }
    }

    /// POST brut (multipart) vers `/webupload.cgi` pour le firmware ou la
    /// restauration de configuration.
    pub fn post_bytes(&self, path: &str, content_type: &str, body: &[u8]) -> Result<Value> {
        let url = format!("{}{}", self.base(), path);
        let cookie = self.cookie_header()?;

        match self
            .agent
            .post(&url)
            .set("Cookie", &cookie)
            .set("Content-Type", content_type)
            .send_bytes(body)
        {
            Ok(resp) => {
                let text = resp.into_string().context("réponse illisible")?;
                if text.trim().is_empty() {
                    return Ok(serde_json::json!({ "cmd_status": "Success" }));
                }
                serde_json::from_str(&text).with_context(|| {
                    format!(
                        "JSON invalide sur {path} : {}",
                        &text[..text.len().min(160)]
                    )
                })
            }
            Err(ureq::Error::Status(401, _)) => {
                bail!("session expirée ou refusée (401) — relance la commande")
            }
            Err(ureq::Error::Status(code, _)) => bail!("HTTP {code} sur {path}"),
            Err(e) => bail!("erreur réseau sur {path} : {e}"),
        }
    }

    pub fn info(&self) -> Result<Value> {
        self.get("DynUpdate=about_sys")
    }
    pub fn wifi(&self) -> Result<Value> {
        self.get("CfgType=get_wifi_cfg")
    }
    pub fn clients(&self) -> Result<Value> {
        self.get("CfgType=get_client_list")
    }
    pub fn lan(&self) -> Result<Value> {
        self.get("CfgType=get_cfg&filetype=lan")
    }
    pub fn apn(&self) -> Result<Value> {
        self.get("CfgType=get_apn_cfg")
    }
    pub fn status(&self) -> Result<Value> {
        self.get("FileID=16&sect_name=NWSTAT")
    }
    pub fn firewall(&self) -> Result<Value> {
        self.get("FileID=3")
    }
    pub fn account(&self) -> Result<Value> {
        self.get("FileID=1&sect_name=DEVICE")
    }
}

pub fn extract_sid(set_cookie: &str) -> Option<String> {
    set_cookie
        .split(';')
        .find_map(|part| part.trim().strip_prefix("qSessId=").map(|v| v.to_string()))
}

// ---------------------------------------------------------------------------
// Helpers partagés
// ---------------------------------------------------------------------------

/// Décode l'obfuscation "4 chiffres par caractère" du firmware D-Link.
/// Ce n'est PAS du chiffrement : simple décalage ASCII.
pub fn decode_passwd(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i + 3 < chars.len() {
        let g = &chars[i..i + 4];
        let mut prefix = String::new();
        if g[0] == '0' {
            if g[1] != '0' {
                prefix.push(g[1]);
            }
        } else {
            prefix.push(g[0]);
            prefix.push(g[1]);
        }
        let last = g[3].to_digit(10).unwrap_or(0) as i32;
        let code = if g[2] == '4' { last - 8 } else { last + 2 };
        let full = format!("{prefix}{code}");
        if let Ok(n) = full.parse::<u32>() {
            if let Some(ch) = char::from_u32(n) {
                out.push(ch);
            }
        }
        i += 4;
    }
    out
}

/// Encode selon la même obfuscation (inverse de `decode_passwd`).
/// Utile pour simuler une écriture Wi-Fi en mode démo.
pub fn encode_passwd(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let code = (ch as u32).to_string();
        let (prefix, last) = if code.len() == 2 {
            (format!("0{}", &code[0..1]), code[1..2].to_string())
        } else {
            (code[0..2].to_string(), code[2..3].to_string())
        };
        let d = last.parse::<i32>().unwrap_or(0);
        if d <= 1 {
            out.push_str(&format!("{prefix}4{}", d + 8));
        } else {
            out.push_str(&format!("{prefix}5{}", d - 2));
        }
    }
    out
}

/// Équivalent de `encodeURIComponent` (utilisé par le JS du routeur).
pub fn uri_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Équivalent de `decodeURIComponent` (tolérant : laisse tel quel si invalide).
pub fn uri_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(hex) = text.get(i + 1..i + 3) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn human_duration(value: &str) -> String {
    let Ok(seconds) = value.parse::<i64>() else {
        return "-".to_string();
    };
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}min {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}min", seconds / 3600, (seconds % 3600) / 60)
    }
}

pub fn mask(value: &str, keep: usize) -> String {
    if value.is_empty() || value == "-" {
        return "-".to_string();
    }
    let len = value.chars().count();
    if len <= keep * 2 {
        return format!(
            "{}{}",
            value.chars().take(keep).collect::<String>(),
            "*".repeat(len.saturating_sub(keep))
        );
    }
    let head: String = value.chars().take(keep).collect();
    let tail: String = value.chars().skip(len - keep).collect();
    format!("{head}{}{tail}", "*".repeat(len - keep * 2))
}

pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(cell.chars().count());
            }
        }
    }
    let fmt = |cells: &[String]| -> String {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let pad = widths[i].saturating_sub(c.chars().count());
                format!("{c}{}", " ".repeat(pad))
            })
            .collect::<Vec<_>>()
            .join("  ")
    };
    let mut out = String::new();
    out.push_str(&fmt(&headers
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()));
    out.push('\n');
    out.push_str(
        &widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("  "),
    );
    for row in rows {
        out.push('\n');
        out.push_str(&fmt(row));
    }
    out
}

pub fn s<'a>(v: &'a Value, path: &str) -> &'a str {
    v.pointer(path).and_then(Value::as_str).unwrap_or("-")
}

/// Comme `s`, mais convertit aussi les nombres et booléens en texte.
/// Le firmware mélange allègrement chaînes ("300") et nombres (150).
pub fn snum(v: &Value, path: &str) -> String {
    match v.pointer(path) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) if !other.is_null() => other.to_string(),
        _ => "-".to_string(),
    }
}
