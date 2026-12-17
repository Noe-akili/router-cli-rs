# À propos de l'application — DWR-932C Controller

> Fiche de présentation détaillée du projet. Pour l'installation et l'usage
> quotidien, voir [README.md](README.md) et [docs/](docs/).

## En une phrase

**`controller`** est une passerelle Rust qui reproduit **toutes** les
fonctionnalités du site d'administration du routeur **D-Link DWR-932C**
(`http://192.168.0.1`), les expose via une **API HTTP/JSON versionnée** et une
**interface web moderne**, tout en gardant le contrôle des écritures
(désactivées par défaut, actions sensibles confirmées, journal d'audit).

## À qui s'adresse-t-elle ?

- Aux propriétaires d'un DWR-932C qui veulent automatiser ou superviser leur
  routeur sans cliquer dans l'interface d'origine.
- Aux développeurs qui ont besoin d'un **point d'intégration stable** (Rust,
  Python, JavaScript, Go, shell…) pour lire et modifier la configuration.
- Aux administrateurs qui veulent une **vue d'ensemble** et un **audit de
  sécurité** du routeur.

Elle ne fonctionne que sur un équipement possédé ou pour lequel une
autorisation écrite a été donnée.

## Le problème résolu

Le site du firmware est ancien, non documenté, et expose des opérations
d'écriture via des requêtes peu explicites :

- lecture : `GET /data.ria?<requête>` ;
- écriture : `GET /data.ria?token=1` puis `POST /webpost.cgi` avec `authID` ;
- upload : `POST /webupload.cgi` en multipart ;
- session unique, cookies `qSessId` / `DWRLOGGED*`, mot de passe Wi-Fi obfusqué.

`controller` encapsule ce protocole derrière une API claire, sérialise l'unique
session administrateur, met les lectures en cache et protège les actions
destructrices.

## Ce que l'application couvre

| Domaine | Fonctionnalités reproduites |
|---|---|
| **Système** | informations appareil, compte admin, langue, date/heure et SNTP, firmware/FOTA, gestion d'alimentation, affichage LCD, journaux système, sauvegarde de configuration, redémarrage, réinitialisation usine |
| **Wi-Fi** | radio on/off, SSID, canal, largeur, mode, sécurité WPA/WPA2/WEP, visibilité, WPS (PBC/PIN), génération de clé, filtre MAC, liste des clients associés |
| **Internet 4G** | statut réseau, profils APN, authentification APN, SIM (PIN/PUK), sélection d'opérateur/PLMN, balayage des réseaux, connexion/déconnexion, consommation et remise à zéro des compteurs |
| **Réseau local** | adresse IP du routeur, masque, DHCP, plage d'adresses, baux |
| **Pare-feu** | activation, politique par défaut, DMZ, accès à l'administration depuis le WAN, UPnP, redirections de ports (TCP/UDP), filtres IP, filtres URL |
| **Applications** | SMS (envoi, lecture, marquage lu, suppression), USSD (envoi/annulation/réponse), diagnostics ping/traceroute (lecture des résultats) |
| **Audit** | score de sécurité A–E, points d'attention (mot de passe faible, WPS, DMZ, WAN exposé, firmware ancien, HTTP en clair), secrets masqués |
| **Multi-routeurs** | profils enregistrés dans `profiles.json` (0600), ajout/modification/suppression, activation et bascule, écritures autorisées ou en lecture seule par profil |
| **Appareils** | blocage/déblocage d'une MAC (liste noire + filtrage MAC), état « Bloqué/Autorisé » dans la liste des clients |
| **Tauri (Ubuntu + Android)** | application native empaquetant l'interface et le contrôleur (APK arm64, `.deb`, `.AppImage`) |

## Les trois binaires

| Binaire | Rôle | Écritures |
|---|---|---|
| **`controller`** | passerelle complète : API `/api/v1`, interface web, session unique, confirmations, audit | oui, avec `--allow-write` |
| `dlinkctl` | CLI de diagnostic rapide | non (lecture seule) |
| `server` | ancienne console web | non (lecture seule) |

`controller` est le binaire recommandé ; les deux autres restent disponibles
pour la compatibilité et le diagnostic.

L'application **Tauri v2** (`src-tauri/`) embarque `controller` et l'interface
web pour **Ubuntu** (`.deb`, `.AppImage`) et **Android** (APK arm64). Le
contrôleur embarqué démarre en mode démo et l'utilisateur ajoute/active ses
routeurs réels depuis la page « Routeurs ».

## Architecture

```
Navigateur / scripts / SDK
          │  HTTP/JSON
          ▼
   ┌─────────────────────────────────────────────┐
   │ controller (Rust / axum)                     │
   │                                              │
   │  api.rs        routes /api/v1 + web statique │
   │  mod.rs        session unique, cache 5 s,    │
   │                confirmations, journal        │
   │  model.rs      normalisation + audit          │
   │  demo.rs       état simulé + écritures        │
   │  lib.rs        client routeur (login,         │
   │                data.ria, webpost, upload)     │
   └───────────────────┬──────────────────────────┘
                       │  HTTP (protocole firmware)
                       ▼
              D-Link DWR-932C — 192.168.0.1
```

### Principes de conception

1. **Une route, un contrôleur** : chaque domaine (Wi-Fi, Internet, LAN,
   pare-feu, système, applications) possède ses handlers et sa vue normalisée.
2. **Session unique** : le firmware n'accepte qu'un administrateur à la fois.
   Toutes les requêtes sont sérialisées ; un `401` déclenche une reconnexion.
3. **Cache court** : les lectures sont mises en cache 5 s pour éviter de
   marteler le routeur ; toute écriture vide le cache.
4. **Secrets masqués par défaut** : IMEI, IMSI, mots de passe, PIN et clés
   Wi-Fi ne sortent qu'avec `?reveal=1` sur les endpoints prévus.
5. **Écritures opt-in (double verrou)** : sans `--allow-write`, toute
   modification renvoie `403` (`meta.writes_permitted=false`). Même avec le
   flag, un profil de routeur peut rester en lecture seule
   (`profile.allow_write=false`). Le contrôleur est un observateur par défaut.
5bis. **Multi-routeurs** : chaque profil (hôte, utilisateur, mot de passe,
   mode démo, allow_write) est stocké dans `<data-dir>/profiles.json` en mode
   `0600` ; l'API ne renvoie jamais les mots de passe. Activer un profil
   réinitialise la session et le cache. Le blocage d'un appareil ajoute une
   entrée `x_macN` en liste noire et active le filtrage MAC ; le déblocage
   désactive le filtrage si la liste noire devient vide.
6. **Confirmation explicite** : redémarrage, reset usine et changement de
   sécurité Wi-Fi exigent un jeton à usage unique valable 120 s.
7. **Traçabilité** : chaque écriture est journalisée en JSON Lines dans
   `controller-audit.log`, secrets expurgés.

## API

- Base : `http://127.0.0.1:8787/api/v1`
- Format : JSON ; uploads en octets bruts (`application/octet-stream`).
- Réponse d'écriture : `{"ok": true, "result": {...}}`.
- Erreurs : `{"error": {"code": ..., "message": ...}}`.
- Documentation complète : [docs/API.md](docs/API.md)
- Spécification OpenAPI 3 (génération de SDK) :
  [docs/openapi.yaml](docs/openapi.yaml)

Quelques routes représentatives :

| Méthode | Route | Usage |
|---|---|---|
| `GET` | `/state` | état complet de tous les domaines |
| `GET` | `/wifi`, `/internet`, `/lan`, `/firewall`, `/apps` | lecture par domaine |
| `PUT` | `/wifi/radio`, `/wifi/security`, `/lan`, `/firewall/dmz` | configuration |
| `POST` | `/internet/connect`, `/apps/sms/send`, `/apps/ussd/send` | actions |
| `POST` | `/actions/{action}/prepare` puis `/commit` | actions sensibles |
| `POST` | `/system/firmware/upload`, `/system/restore` | fichiers |
| `GET` | `/audit` | score et recommandations |
| `GET`/`POST` | `/profiles` | lister / ajouter un routeur |
| `PUT`/`DELETE` | `/profiles/{id}` | modifier / supprimer un profil |
| `POST` | `/profiles/{id}/activate` | changer de routeur actif |
| `POST` | `/wifi/mac-filter/block`, `/wifi/mac-filter/unblock` | bloquer / débloquer un appareil |

## Modes de fonctionnement

### Mode démo

```bash
./target/release/controller --demo --allow-write
```

- aucune requête vers le routeur ;
- état simulé à partir de `demo/*.json` (données assainies) ;
- écritures appliquées en mémoire : parfait pour développer un client ou
  l'interface sans risque.

### Mode live

```bash
DLINK_PASSWORD='<mot-de-passe>' ./target/release/controller --allow-write
```

- connexion réelle au routeur (Wi-Fi du routeur requis) ;
- une seule session admin ;
- cache 5 s et reconnexion automatique sur `401`.

## Pile technique

- **Rust** édition 2021.
- **axum 0.7** / **tokio** pour le serveur HTTP asynchrone.
- **ureq** pour le client HTTP synchrone du routeur (exécuté dans
  `spawn_blocking`).
- **serde / serde_json** pour les échanges JSON.
- **clap** pour la ligne de commande.
- **tower-http** pour servir l'interface statique.
- Interface web sans dépendance externe : HTML, CSS, JavaScript natifs.

## Installation

```bash
git clone https://github.com/Noe-akili/router-cli-rs.git
cd router-cli-rs
cargo build --release
./target/release/controller --demo --allow-write
```

Ou, si le dépôt est un monorepo, se placer dans le sous-dossier du projet
Rust avant `cargo build`.

## Configuration

| Option | Variable | Défaut |
|---|---|---|
| `--host` | `DLINK_HOST` | `192.168.0.1` |
| `--user` | `DLINK_USER` | `admin` |
| `--password` | `DLINK_PASSWORD` | aucun (obligatoire en live) |
| `--bind` | — | `127.0.0.1:8787` |
| `--demo` | — | off |
| `--allow-write` | — | off |
| `--web-dir` | — | `web` |
| `--data-dir` | — | `data` |

## Arborescence

```
router-cli-rs/
├── src/
│   ├── lib.rs              # client routeur + helpers d'encodage
│   ├── main.rs             # CLI dlinkctl
│   ├── controller/
│   │   ├── mod.rs          # session, cache, écritures, audit
│   │   ├── model.rs        # normalisation, score de sécurité
│   │   ├── demo.rs         # état et écritures simulés
│   │   └── api.rs          # routes /api/v1 + service web
│   └── bin/
│       ├── controller.rs   # binaire controller
│       └── server.rs       # ancienne console lecture seule
├── web/                    # interface HTML/CSS/JS
├── demo/                   # données de démo assainies
├── docs/                   # README, API, CLI, OpenAPI
├── scripts/                # génération des données de démo
├── mirror/                 # copie locale du site d'origine (gitignoré)
├── README.md
└── APP.md                  # ce fichier
```

`mirror/` contient des données réelles du routeur (IMEI, MAC, clé Wi-Fi
obfusquée) : il est **exclu de Git** et ne doit pas être partagé.

## Sécurité et éthique

- Le contrôleur écoute sur **localhost** par défaut. L'exposer sur `0.0.0.0`
  donne à tout le réseau le pouvoir de lire et modifier le routeur.
- Le mot de passe admin est détenu par le processus : protège le répertoire de
  données et l'accès à l'API.
- Le segment contrôleur → routeur reste en **HTTP non chiffré**, comme le
  firmware d'origine ; les secrets y circulent en clair sur le Wi-Fi.
- Ne pas utiliser l'outil sur un routeur qui ne t'appartient pas.
- Les actions destructrices sont volontairement ralenties par le mécanisme de
  confirmation ; ne le contourne pas sans raison.

## Limites connues

- Le **déclenchement** exact de ping/traceroute n'est pas présent dans le
  firmware analysé : seuls les résultats sont lisibles.
- Le parseur dépend des réponses du firmware `01.08.DME` ; un autre modèle ou
  une autre version peut nécessiter des ajustements.
- Pas de chiffrement TLS entre le contrôleur et le routeur.
- Pas de multi-utilisateur : une seule session routeur, un seul secret admin.

## Feuille de route possible

- Génération de SDK clients depuis `docs/openapi.yaml` (Python, TypeScript, Go).
- Planification de sauvegardes et d'exports.
- Notifications sur changements d'état (quota, nouveaux clients, WAN exposé).
- Support d'autres firmwares D-Link proches.

## Licence et avertissement

Projet privé/éducatif. Vérifie la licence du dépôt avant réutilisation.
L'auteur décline toute responsabilité en cas d'utilisation sur un équipement
non autorisé ou de perte de configuration.
