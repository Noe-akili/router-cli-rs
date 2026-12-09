# `controller` — référence CLI

Binaire : `controller` (construit par `cargo build --release` dans
`target/release/controller`).

```
controller [OPTIONS]
```

## Options

| Option | Variable d'environnement | Défaut | Description |
|---|---|---|---|
| `--host <IP>` | `DLINK_HOST` | `192.168.0.1` | Adresse du routeur. |
| `--user <NOM>` | `DLINK_USER` | `admin` | Compte administrateur. |
| `--password <MDP>` | `DLINK_PASSWORD` | aucun (obligatoire en live) | Mot de passe admin en clair. |
| `--bind <ADRESSE>` | — | `127.0.0.1:8787` | Adresse d'écoute HTTP du contrôleur. |
| `--demo` | — | désactivé | Utilise l'état simulé, n'envoie rien au routeur. |
| `--allow-write` | — | désactivé | Autorise les écritures vers le routeur. |
| `--web-dir <CHEMIN>` | — | `web` | Répertoire de l'interface statique. |
| `--data-dir <CHEMIN>` | — | `data` | Répertoire du journal d'audit. |
| `--help` | — | — | Aide complète. |
| `--version` | — | — | Version du binaire. |

Les variables d'environnement évitent d'exposer le mot de passe dans
l'historique du shell.

## Exemples

### Démonstration complète (sans routeur)

```bash
./target/release/controller --demo --allow-write --data-dir /tmp/controller-demo
# ➜ http://127.0.0.1:8787
```

Toutes les lectures et écritures sont simulées ; l'état revient à son état
initial à chaque redémarrage.

### Routeur réel, lecture seule

```bash
DLINK_PASSWORD='<mot-de-passe>' ./target/release/controller
```

Seules les routes `GET` fonctionnent ; les écritures renvoient `403`.

### Routeur réel, avec écritures

```bash
DLINK_PASSWORD='<mot-de-passe>' ./target/release/controller --allow-write
```

### Écoute sur une autre interface (déconseillé)

```bash
./target/release/controller --allow-write --bind 0.0.0.0:8787
```

Le contrôleur affiche un avertissement : toute machine du réseau pourrait
piloter le routeur.

### Fichiers personnalisés

```bash
./target/release/controller \
  --web-dir /srv/controller/web \
  --data-dir /var/lib/controller \
  --bind 127.0.0.1:9000 \
  --demo
```

## Vérifications rapides

```bash
# Santé du contrôleur
curl -s http://127.0.0.1:8787/api/v1/health | jq

# État complet (secrets masqués)
curl -s http://127.0.0.1:8787/api/v1/state | jq

# Wifi + clients
curl -s http://127.0.0.1:8787/api/v1/wifi | jq

# Révéler le mot de passe Wi-Fi (lecture seulement)
curl -s 'http://127.0.0.1:8787/api/v1/state?reveal=1' | jq '.wifi.config.wpa_passphrase'
```

Pour les écritures et les jetons de confirmation, voir [API.md](API.md).

## Anciens binaires

- `dlinkctl` — CLI de lecture seule (commandes `info`, `wifi`, `clients`,
  `lan`, `apn`, `audit`, `all`). Pratique pour un diagnostic rapide.
- `server` — ancienne console web de lecture seule (port `8080`). Elle sert
  toujours `/api/overview` ; `controller` expose aussi ces routes de
  compatibilité.

`controller` reste la passerelle recommandée : une seule session, écritures
contrôlées et journalisées.
