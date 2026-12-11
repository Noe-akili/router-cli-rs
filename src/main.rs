//! dlinkctl — CLI d'administration en lecture d'un routeur D-Link DWR-932C.
//!
//! ⚠️  À utiliser UNIQUEMENT sur un équipement qui t'appartient.

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use dlinkctl::{decode_passwd, human_duration, mask, s, table, Router, DEFAULT_HOST, DEFAULT_USER};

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
// CLI
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(
    name = "dlinkctl",
    about = "Administration en lecture du routeur D-Link DWR-932C",
    after_help = "N'utilise cet outil que sur un routeur qui t'appartient."
)]
struct Cli {
    /// IP du routeur
    #[arg(long, global = true, default_value = DEFAULT_HOST)]
    host: String,

    /// Nom d'utilisateur de l'interface d'admin
    #[arg(long, global = true, default_value = DEFAULT_USER)]
    user: String,

    /// Mot de passe admin (sinon variable ROUTER_PASSWORD, sinon demandé)
    #[arg(long, global = true)]
    password: Option<String>,

    /// Sortie JSON brute
    #[arg(long, global = true)]
    json: bool,

    /// Afficher IMEI / IMSI en clair
    #[arg(long, global = true)]
    show_ids: bool,

    /// Afficher le mot de passe Wi-Fi en clair
    #[arg(long, global = true)]
    show_password: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Informations système (modèle, firmware, IMEI...)
    Info,
    /// Configuration Wi-Fi (SSID, canal, mot de passe, WPS)
    Wifi,
    /// Appareils connectés au Wi-Fi
    Clients,
    /// Configuration LAN / DHCP
    Lan,
    /// Profils APN (4G/LTE)
    Apn,
    /// Statut réseau / quota data
    Status,
    /// Pare-feu, DMZ, accès WAN
    Firewall,
    /// Audit de sécurité simple
    Audit,
    /// Tout afficher
    All,
    /// Fermer la session
    Logout,
}

// ---------------------------------------------------------------------------
// Affichage
// ---------------------------------------------------------------------------

fn show_info(data: &Value, show_ids: bool) {
    let id = |v: &str| if show_ids { v.to_string() } else { mask(v, 4) };
    let rows = vec![
        vec!["Modèle".into(), s(data, "/model_name").into()],
        vec!["Firmware".into(), s(data, "/fw_ver").into()],
        vec!["Révision".into(), s(data, "/revision_number").into()],
        vec!["Modem".into(), s(data, "/modem_ver").into()],
        vec!["Matériel".into(), s(data, "/hw_ver").into()],
        vec!["MAC LAN".into(), s(data, "/lan_mac").into()],
        vec!["IMEI".into(), id(s(data, "/imei"))],
        vec!["IMSI".into(), id(s(data, "/imsi"))],
        vec!["Numéro".into(), s(data, "/my_number").into()],
        vec!["Numéro de série".into(), s(data, "/fullsn").into()],
    ];
    println!("{}", table(&["Champ", "Valeur"], &rows));
    if !show_ids {
        println!("\n(IMEI/IMSI masqués — utilise --show-ids pour les afficher)");
    }
}

fn show_wifi(data: &Value, show_password: bool) {
    let passwd = decode_passwd(s(data, "/wifi/AP1/wpa_passphrase"));
    let wps_on = s(data, "/wifi/WPS/enable") == "1";
    let shown = if show_password {
        passwd.clone()
    } else {
        "*".repeat(passwd.chars().count())
    };
    let rows = vec![
        vec!["SSID".into(), s(data, "/wifi/AP1/ssid").into()],
        vec!["Actif".into(), yes_no(s(data, "/wifi/AP1/enable"))],
        vec!["Canal".into(), s(data, "/wifi/AP1/channel").into()],
        vec!["SSID caché".into(), yes_no(s(data, "/wifi/AP1/hidden"))],
        vec![
            "Sécurité (code)".into(),
            s(data, "/wifi/AP1/security").into(),
        ],
        vec![
            "Auth WPA (code)".into(),
            s(data, "/wifi/AP1/wpa_auth").into(),
        ],
        vec!["Mot de passe".into(), shown],
        vec![
            "WPS".into(),
            if wps_on {
                "activé".into()
            } else {
                "désactivé".into()
            },
        ],
        vec![
            "Code PIN WPS".into(),
            s(data, "/wifi/WPS/enrollee_pin").into(),
        ],
        vec!["Clients max".into(), s(data, "/wifi/AP1/max_sta").into()],
    ];
    println!("{}", table(&["Champ", "Valeur"], &rows));
    if !show_password {
        println!("\n(Mot de passe masqué — utilise --show-password pour l'afficher)");
    }
    if wps_on {
        println!(
            "\n⚠️  WPS activé : le PIN WPS peut être cassé (brute force / Pixie Dust).\n   \
             Désactive-le dans l'interface si tu n'en as pas besoin."
        );
    }
}

fn yes_no(v: &str) -> String {
    match v {
        "1" => "oui".into(),
        "0" => "non".into(),
        other => other.into(),
    }
}

fn show_clients(data: &Value) {
    let mut rows = Vec::new();
    if let Some(list) = data.get("clilist").and_then(Value::as_array) {
        for c in list {
            if s(c, "/mac").is_empty() || s(c, "/mac") == "-" {
                continue;
            }
            rows.push(vec![
                if s(c, "/hname") == "-" {
                    "-".into()
                } else {
                    s(c, "/hname").into()
                },
                s(c, "/ip").into(),
                s(c, "/mac").into(),
                human_duration(s(c, "/conntm")),
                s(c, "/leasetm").into(),
            ]);
        }
    }
    let count = data
        .get("client_num")
        .and_then(Value::as_str)
        .unwrap_or("?");
    println!("Clients connectés : {count}\n");
    println!(
        "{}",
        table(
            &["Nom", "IP", "MAC", "Connecté depuis", "Bail (min)"],
            &rows
        )
    );
}

fn show_lan(data: &Value) {
    let rows = vec![
        vec!["IP routeur".into(), s(data, "/lan/LAN/ip4_addr").into()],
        vec!["Masque".into(), s(data, "/lan/LAN/ip4_subnet_mask").into()],
        vec!["DHCP".into(), yes_no(s(data, "/lan/DHCP4S/enable"))],
        vec!["Début plage".into(), s(data, "/lan/DHCP4S/start_ip").into()],
        vec!["Nb adresses".into(), s(data, "/lan/DHCP4S/num").into()],
        vec![
            "Bail".into(),
            human_duration(s(data, "/lan/DHCP4S/inflease")),
        ],
    ];
    println!("{}", table(&["Champ", "Valeur"], &rows));
}

fn show_apn(data: &Value) {
    let mut rows = Vec::new();
    if let Some(apn) = data.get("apn").and_then(Value::as_object) {
        let mut keys: Vec<&String> = apn.keys().filter(|k| k.starts_with("APN_")).collect();
        keys.sort();
        for key in keys {
            let cfg = &apn[key];
            rows.push(vec![
                key.clone(),
                match s(cfg, "/apn") {
                    "" | "-" => "(vide)".into(),
                    v => v.into(),
                },
                s(cfg, "/uname").into(),
                s(cfg, "/auth").into(),
            ]);
        }
    }
    println!(
        "{}",
        table(&["Profil", "APN", "Utilisateur", "Auth"], &rows)
    );
}

fn show_status(data: &Value) {
    let rows = vec![
        vec!["Wi-Fi STA".into(), s(data, "/WiFi_STA").into()],
        vec!["Quota activé".into(), s(data, "/NWSTAT/enable").into()],
        vec!["Limite (Mo)".into(), s(data, "/NWSTAT/quota_limit").into()],
        vec![
            "Bloquer au-delà de (%)".into(),
            s(data, "/NWSTAT/block_onlimit").into(),
        ],
        vec!["Type SIM".into(), s(data, "/NWSTAT/bm_sim_type").into()],
        vec![
            "Total data (Mo)".into(),
            s(data, "/NWSTAT/bm_data_total").into(),
        ],
    ];
    println!("{}", table(&["Champ", "Valeur"], &rows));
}

fn show_firewall(data: &Value) {
    let rows = vec![
        vec!["Pare-feu".into(), yes_no(s(data, "/Firewall/enable"))],
        vec!["DMZ".into(), yes_no(s(data, "/DMZ/enable"))],
        vec!["DMZ IP".into(), s(data, "/DMZ/ip").into()],
        vec![
            "Admin depuis WAN (IPv4)".into(),
            s(data, "/WAN_ACCESS/v4_allow").into(),
        ],
        vec![
            "Admin depuis WAN (IPv6)".into(),
            s(data, "/WAN_ACCESS/v6_allow").into(),
        ],
        vec!["Port admin".into(), s(data, "/WAN_ACCESS/port").into()],
        vec!["UPnP (code)".into(), s(data, "/Upnp/enable").into()],
    ];
    println!("{}", table(&["Champ", "Valeur"], &rows));
}

// ---------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Critique,
    Eleve,
    Moyen,
    Info,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Level::Critique => "CRITIQUE",
            Level::Eleve => "ÉLEVÉ",
            Level::Moyen => "MOYEN",
            Level::Info => "INFO",
        }
    }
}

struct Finding {
    level: Level,
    title: String,
    detail: String,
}

fn audit(router: &Router, cli_password: &str) -> Result<()> {
    let info = router.info()?;
    let wifi = router.wifi()?;
    let account = router.account()?;
    let firewall = router.firewall()?;

    let mut findings: Vec<Finding> = Vec::new();
    let mut add = |level: Level, title: &str, detail: String| {
        findings.push(Finding {
            level,
            title: title.to_string(),
            detail,
        })
    };

    add(
        Level::Moyen,
        "Interface d'admin en HTTP (non chiffré)",
        "Identifiants et cookies circulent en clair. Un attaquant sur le même \
         Wi-Fi peut les intercepter (sniffing / ARP spoofing)."
            .into(),
    );

    let stored = s(&account, "/DEVICE/web_passwd");
    let clear = if stored == "-" || stored.is_empty() {
        cli_password.to_string()
    } else {
        decode_passwd(stored)
    };
    let weak = clear.chars().count() < 10
        || clear.chars().all(|c| c.is_ascii_digit())
        || COMMON_PASSWORDS.contains(&clear.to_lowercase().as_str());
    if weak {
        add(
            Level::Eleve,
            "Mot de passe administrateur faible",
            format!(
                "Longueur {}, {}. Utilise une phrase de passe longue et unique.",
                clear.chars().count(),
                if clear.chars().all(|c| c.is_ascii_digit()) {
                    "chiffres uniquement"
                } else {
                    "mot courant"
                }
            ),
        );
    }

    if s(&wifi, "/wifi/WPS/enable") == "1" {
        add(
            Level::Eleve,
            "WPS activé",
            "Le PIN WPS est vulnérable au brute force et au Pixie Dust. \
             Désactive WPS si tu ne l'utilises pas."
                .into(),
        );
    }

    let modem = s(&info, "/modem_ver");
    if let Some(date) = modem.rsplit('_').next().filter(|d| d.len() == 6) {
        if let Ok(year) = date[0..2].parse::<i32>() {
            let year = 2000 + year;
            if year <= 2023 {
                add(
                    Level::Moyen,
                    "Firmware ancien",
                    format!(
                        "Daté de {year} ({modem}). Vérifie les mises à jour chez \
                         D-Link : des CVE publiques existent souvent."
                    ),
                );
            }
        }
    }

    let v4 = s(&firewall, "/WAN_ACCESS/v4_allow");
    if !matches!(v4, "0" | "" | "-") {
        add(
            Level::Critique,
            "Administration accessible depuis Internet",
            "L'interface d'admin répond sur le WAN : désactive l'accès distant \
             (WAN access) immédiatement."
                .into(),
        );
    }

    if s(&firewall, "/DMZ/enable") == "1" {
        add(
            Level::Eleve,
            "DMZ activée",
            "Un hôte est exposé sans filtrage. À éviter sauf besoin précis.".into(),
        );
    }

    if s(&firewall, "/Upnp/enable") == "2" {
        add(
            Level::Info,
            "UPnP peut-être activé (code 2)",
            "UPnP permet aux applications d'ouvrir des ports seules. À désactiver \
             si non utilisé (vérifie l'interface)."
                .into(),
        );
    }

    findings.sort_by_key(|f| f.level);
    println!("=== Audit de sécurité du routeur ===\n");
    for f in &findings {
        println!("[{}] {}", f.level.label(), f.title);
        println!("        {}\n", f.detail);
    }
    println!("Total : {} point(s) d'attention.", findings.len());
    println!("\nRappel : ces tests sont légitimes uniquement sur TON équipement.");
    Ok(())
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn main() -> Result<()> {
    let cli = Cli::parse();

    let password = match cli
        .password
        .clone()
        .or_else(|| std::env::var("ROUTER_PASSWORD").ok())
    {
        Some(p) => p,
        None => rpassword::prompt_password(format!(
            "Mot de passe admin pour {}@{} : ",
            cli.user, cli.host
        ))?,
    };

    let mut router = Router::new(&cli.host, &cli.user, &password);
    router.login()?;

    let result = (|| -> Result<()> {
        match cli.command {
            Command::Info => {
                let data = router.info()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_info(&data, cli.show_ids);
                }
            }
            Command::Wifi => {
                let data = router.wifi()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_wifi(&data, cli.show_password);
                }
            }
            Command::Clients => {
                let data = router.clients()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_clients(&data);
                }
            }
            Command::Lan => {
                let data = router.lan()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_lan(&data);
                }
            }
            Command::Apn => {
                let data = router.apn()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_apn(&data);
                }
            }
            Command::Status => {
                let data = router.status()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_status(&data);
                }
            }
            Command::Firewall => {
                let data = router.firewall()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    show_firewall(&data);
                }
            }
            Command::Audit => {
                if cli.json {
                    let bundle = json!({
                        "info": router.info()?,
                        "wifi": router.wifi()?,
                        "account": router.account()?,
                        "firewall": router.firewall()?,
                    });
                    println!("{}", serde_json::to_string_pretty(&bundle)?);
                } else {
                    audit(&router, &password)?;
                }
            }
            Command::All => {
                if cli.json {
                    let bundle = json!({
                        "info": router.info()?,
                        "wifi": router.wifi()?,
                        "clients": router.clients()?,
                        "lan": router.lan()?,
                        "apn": router.apn()?,
                        "status": router.status()?,
                        "firewall": router.firewall()?,
                    });
                    println!("{}", serde_json::to_string_pretty(&bundle)?);
                } else {
                    println!("### Informations système ###");
                    show_info(&router.info()?, cli.show_ids);
                    println!("\n### Wi-Fi ###");
                    show_wifi(&router.wifi()?, cli.show_password);
                    println!("\n### Clients ###");
                    show_clients(&router.clients()?);
                    println!("\n### LAN / DHCP ###");
                    show_lan(&router.lan()?);
                    println!("\n### APN ###");
                    show_apn(&router.apn()?);
                    println!("\n### Statut réseau ###");
                    show_status(&router.status()?);
                    println!("\n### Pare-feu ###");
                    show_firewall(&router.firewall()?);
                }
            }
            Command::Logout => println!("Session fermée."),
        }
        Ok(())
    })();

    router.logout();
    result
}
