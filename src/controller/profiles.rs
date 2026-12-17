//! Profils de routeurs : plusieurs contrôleurs, un seul actif à la fois.
//!
//! Le fichier `<data-dir>/profiles.json` contient la liste des routeurs
//! connus et l'identifiant du profil actif. Les mots de passe y sont stockés
//! en clair mais le fichier est créé en mode `0600` et l'API ne les renvoie
//! jamais.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{Config, Inner};

fn default_user() -> String {
    crate::DEFAULT_USER.to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_user")]
    pub user: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub demo: bool,
    #[serde(default = "default_true")]
    pub allow_write: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("profiles.json")
}

pub fn load_or_init(cfg: &Config) -> Result<Store> {
    let file = path(&cfg.data_dir);
    let mut store = match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str::<Store>(&text)
            .with_context(|| format!("lecture de {}", file.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store {
            active: String::new(),
            profiles: Vec::new(),
        },
        Err(e) => return Err(e).with_context(|| format!("lecture de {}", file.display())),
    };

    if store.profiles.is_empty() {
        store.profiles.push(Profile {
            id: "default".into(),
            name: if cfg.demo {
                "Mode démo".into()
            } else {
                format!("Routeur {}", cfg.host)
            },
            host: cfg.host.clone(),
            user: cfg.user.clone(),
            password: cfg.password.clone(),
            demo: cfg.demo,
            allow_write: cfg.allow_write,
        });
    }
    if !store.profiles.iter().any(|p| p.id == store.active) {
        store.active = store.profiles[0].id.clone();
    }
    save(cfg, &store)?;
    Ok(store)
}

pub fn save(cfg: &Config, store: &Store) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("création de {}", cfg.data_dir.display()))?;
    let file = path(&cfg.data_dir);
    let text = serde_json::to_string_pretty(store)?;
    std::fs::write(&file, text).with_context(|| format!("écriture de {}", file.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn public(profile: &Profile, active: bool) -> Value {
    json!({
        "id": profile.id,
        "name": profile.name,
        "host": profile.host,
        "user": profile.user,
        "demo": profile.demo,
        "allow_write": profile.allow_write,
        "has_password": !profile.password.is_empty(),
        "active": active,
    })
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "routeur".into()
    } else {
        out
    }
}

fn unique_id(profiles: &[Profile], base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while profiles.iter().any(|p| p.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn text(body: &Value, key: &str, default: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn banner(profile: &Profile) -> Value {
    json!({
        "id": profile.id,
        "name": profile.name,
        "host": profile.host,
        "user": profile.user,
        "demo": profile.demo,
        "allow_write": profile.allow_write,
        "has_password": !profile.password.is_empty(),
    })
}

impl Inner {
    pub fn profiles_json(&self) -> Value {
        let store = self
            .profiles
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone());
        let list: Vec<Value> = store
            .profiles
            .iter()
            .map(|p| public(p, p.id == store.active))
            .collect();
        json!({
            "meta": self.meta(),
            "active": store.active,
            "profiles": list,
        })
    }

    pub fn create_profile(&self, body: &Value) -> Result<Value> {
        let cfg = self.cfg();
        let name = text(body, "name", &cfg.host);
        let host = text(body, "host", &cfg.host);
        let user = text(body, "user", &cfg.user);
        let demo = body.get("demo").and_then(Value::as_bool).unwrap_or(false);
        let allow_write = body
            .get("allow_write")
            .and_then(Value::as_bool)
            .unwrap_or(cfg.allow_write);
        if !demo && host.is_empty() {
            bail!("hôte requis pour un routeur réel");
        }
        let password = body
            .get("password")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let mut store = self
            .profiles
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou des profils"))?;
        let id = unique_id(&store.profiles, &slug(&name));
        let profile = Profile {
            id,
            name,
            host,
            user,
            password,
            demo,
            allow_write,
        };
        store.profiles.push(profile.clone());
        if store.active.is_empty() {
            store.active = profile.id.clone();
        }
        save(&cfg, &store)?;
        Ok(public(&profile, profile.id == store.active))
    }

    pub fn update_profile(&self, id: &str, body: &Value) -> Result<Value> {
        let cfg = self.cfg();
        let mut store = self
            .profiles
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou des profils"))?;
        let index = store
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| anyhow::anyhow!("profil introuvable : {id}"))?;
        {
            let profile = &mut store.profiles[index];
            if let Some(v) = body.get("name").and_then(Value::as_str) {
                if !v.trim().is_empty() {
                    profile.name = v.trim().to_string();
                }
            }
            if let Some(v) = body.get("host").and_then(Value::as_str) {
                if !v.trim().is_empty() {
                    profile.host = v.trim().to_string();
                }
            }
            if let Some(v) = body.get("user").and_then(Value::as_str) {
                if !v.trim().is_empty() {
                    profile.user = v.trim().to_string();
                }
            }
            if let Some(v) = body.get("password").and_then(Value::as_str) {
                profile.password = v.to_string();
            }
            if let Some(v) = body.get("demo").and_then(Value::as_bool) {
                profile.demo = v;
            }
            if let Some(v) = body.get("allow_write").and_then(Value::as_bool) {
                profile.allow_write = v;
            }
        }
        if !store.profiles[index].demo && store.profiles[index].host.is_empty() {
            bail!("hôte requis pour un routeur réel");
        }
        let updated = store.profiles[index].clone();
        let is_active = store.active == updated.id;
        save(&cfg, &store)?;
        if is_active {
            self.apply_profile(&updated)?;
        }
        Ok(public(&updated, is_active))
    }

    pub fn delete_profile(&self, id: &str) -> Result<()> {
        let cfg = self.cfg();
        let mut store = self
            .profiles
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou des profils"))?;
        if store.active == id {
            bail!("suppression refusée : impossible de supprimer le profil actif");
        }
        if store.profiles.len() <= 1 {
            bail!("suppression refusée : il faut conserver au moins un profil");
        }
        let before = store.profiles.len();
        store.profiles.retain(|p| p.id != id);
        if store.profiles.len() == before {
            bail!("profil introuvable : {id}");
        }
        save(&cfg, &store)?;
        Ok(())
    }

    pub fn activate_profile(&self, id: &str) -> Result<Value> {
        let cfg = self.cfg();
        let mut store = self
            .profiles
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou des profils"))?;
        let profile = store
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("profil introuvable : {id}"))?;
        if !profile.demo && profile.password.is_empty() {
            bail!("mot de passe requis : renseigne-le sur ce profil avant de l'activer");
        }
        self.apply_profile(&profile)?;
        store.active = profile.id.clone();
        save(&cfg, &store)?;
        drop(store);
        Ok(json!({
            "ok": true,
            "active": profile.id,
            "profile": banner(&profile),
            "meta": self.meta(),
            "writes_permitted": self.writes_permitted,
        }))
    }
}
