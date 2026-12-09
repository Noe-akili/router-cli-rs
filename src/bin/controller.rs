//! Binaire `controller` : passerelle unique vers le routeur D-Link DWR-932C.
//!
//! Il détient l'unique session administrateur, sert l'interface web et expose
//! l'API HTTP/JSON `/api/v1`. Les écritures sont désactivées par défaut.

use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::Parser;
use dlinkctl::controller::{api, Config};

#[derive(Parser, Debug)]
#[command(
    name = "controller",
    version,
    about = "Passerelle de contrôle du routeur D-Link DWR-932C",
    long_about = None
)]
struct Args {
    /// Adresse du routeur.
    #[arg(long, env = "DLINK_HOST", default_value = dlinkctl::DEFAULT_HOST)]
    host: String,

    /// Identifiant administrateur.
    #[arg(long, env = "DLINK_USER", default_value = dlinkctl::DEFAULT_USER)]
    user: String,

    /// Mot de passe administrateur (en clair). Requis en mode live.
    #[arg(long, env = "DLINK_PASSWORD")]
    password: Option<String>,

    /// Adresse d'écoute du contrôleur.
    #[arg(long, default_value = "127.0.0.1:8787")]
    bind: String,

    /// Utilise un état simulé : aucun paquet envoyé au routeur.
    #[arg(long)]
    demo: bool,

    /// Autorise les écritures vers le routeur (désactivées par défaut).
    #[arg(long)]
    allow_write: bool,

    /// Répertoire de l'interface web.
    #[arg(long, default_value = "web")]
    web_dir: PathBuf,

    /// Répertoire des données locales (journal d'audit).
    #[arg(long, default_value = "data")]
    data_dir: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let password = args.password.unwrap_or_default();
    if password.is_empty() && !args.demo {
        bail!(
            "mot de passe administrateur requis : passe --password '<mot-de-passe>' \
             ou définis DLINK_PASSWORD"
        );
    }

    let cfg = Config {
        host: args.host,
        user: args.user,
        password,
        demo: args.demo,
        allow_write: args.allow_write,
        data_dir: args.data_dir,
        web_dir: args.web_dir,
        bind: args.bind,
    };

    api::serve(cfg).await
}
