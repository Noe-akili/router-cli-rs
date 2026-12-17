# DWR-932C — contrôleur, API et console

Dépôt : <https://github.com/Noe-akili/router-cli-rs>

Boîte à outils Rust pour administrer un routeur **D-Link DWR-932C**
(firmware `01.08.DME`), en reproduisant le protocole de
`http://192.168.0.1`.

Trois binaires :

1. **`controller`** — passerelle unique lecture/**écriture** : API HTTP/JSON
   `/api/v1`, interface web riche, session administrateur unique, jetons de
   confirmation et journal d'audit. **C'est le binaire recommandé.**
2. **`dlinkctl`** — CLI de diagnostic en lecture seule.
3. **`server`** — ancienne console web lecture seule (port `8080`).

> ⚠️ **Légalité** : à n'utiliser que sur un équipement qui t'appartient ou pour
> lequel tu as une autorisation écrite. Accéder au routeur d'autrui est illégal.

---

## Démarrage rapide

```bash
cd ~/Projects/router-cli-rs
cargo build --release

# Essai sans routeur (état simulé, écritures simulées)
./target/release/controller --demo --allow-write

# Routeur réel (être connecté à son Wi-Fi)
DLINK_PASSWORD='<mot-de-passe>' ./target/release/controller --allow-write
```

➜ Interface et API : <http://127.0.0.1:8787>

Sans `--allow-write`, le contrôleur reste strictement en lecture. Les actions
sensibles (redémarrage, reset usine, changement de sécurité Wi-Fi) exigent un
jeton obtenu via `POST /api/v1/actions/{action}/prepare`.

Documentation complète :

- [docs/README.md](docs/README.md) — architecture, concepts, sécurité.
- [docs/API.md](docs/API.md) — référence de toutes les routes.
- [docs/CLI.md](docs/CLI.md) — options et exemples.
- [docs/openapi.yaml](docs/openapi.yaml) — OpenAPI 3 pour générer des SDK.

---

## Fonctionnalités couvertes

| Domaine | Écrans / paramètres |
|---|---|
| Système | appareil, compte admin, langue, heure/SNTP, firmware/FOTA, alimentation, LCD, journaux, sauvegarde, redémarrage, reset usine |
| Wi-Fi | radio, SSID, canal, largeur, sécurité WPA/WEP, WPS (PBC/PIN), filtre MAC, clients |
| Internet 4G | statut, APN, SIM/PIN/PUK, opérateurs/PLMN, consommation/quota |
| Réseau local | adresse LAN, masque, DHCP, baux |
| Pare-feu | pare-feu, politique, DMZ, accès WAN, UPnP, redirections de ports, filtres IP et URL |
| Applications | SMS (envoi, lecture, suppression), USSD, diagnostics ping/traceroute |
| Audit | score de sécurité, secrets masqués, état agrégé, journal des écritures (`/api/v1/journal`) |
| Multi-routeurs | profils enregistrés (`profiles.json`, mode 0600), activation/bascule, écritures filtrées par profil |
| Appareils | blocage/déblocage d'une adresse MAC (liste noire `x_macN` + filtrage MAC) |

L'interface web existante (`web/`) est servie par `controller` et utilise les
routes de compatibilité `/api/overview`, `/api/audit`, `/api/wifi`, etc.

Un test de bout en bout du mode démo est fourni :

```bash
./target/debug/controller --demo --allow-write --bind 127.0.0.1:8788 \
  --data-dir /tmp/dlinkctl-demo --web-dir web &
python3 scripts/test_demo_api.py
```

---

## Binaires et options

### `controller`

| Option | Défaut | Rôle |
|---|---|---|
| `--host` | `192.168.0.1` (env `DLINK_HOST`) | IP du routeur |
| `--user` | `admin` (env `DLINK_USER`) | compte admin |
| `--password` | `DLINK_PASSWORD` (obligatoire en live) | mot de passe admin |
| `--bind` | `127.0.0.1:8787` | adresse d'écoute |
| `--demo` | off | état simulé, aucun paquet routeur |
| `--allow-write` | off | flag maître des écritures (obligatoire, en plus du profil) |
| `--web-dir` | `web` | interface statique |
| `--data-dir` | `data` | journal `controller-audit.log` et `profiles.json` |

> Les écritures sont soumises à un **double verrou** : `--allow-write` au
> démarrage **et** `allow_write` sur le profil de routeur actif. La page
> « Routeurs » de l'interface web permet d'ajouter des profils, d'en changer et
> de bloquer/débloquer un appareil depuis la page « Appareils ».

---

## Application Tauri (Ubuntu + Android)

Le dossier `src-tauri/` empaquette l'interface web (`web/`) et le contrôleur
Rust dans une application native Tauri v2 :

- **Ubuntu** : paquets `.deb` et `.AppImage` ;
- **Android** : APK (`arm64-v8a`).

Le contrôleur embarqué démarre en **mode démo** sur `127.0.0.1` (port
éphémère) avec le flag maître d'écriture actif ; l'interface ajoute/active les
profils de routeurs réels depuis la page « Routeurs » (les profils sont
conservés dans le répertoire de données de l'application). Les échanges
interface ↔ contrôleur passent par des commandes Tauri (`api_proxy`,
`upload_proxy`), sans dépendre de CORS.

### Construire via GitHub Actions

Le workflow `.github/workflows/tauri.yml` construit automatiquement les deux
cibles à chaque push sur `main` (artefacts téléchargeables depuis l'onglet
Actions) et joint les fichiers à une release brouillon pour les tags `v*`.

### Construire localement (Ubuntu)

Prérequis : Rust stable, `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`,
`librsvg2-dev`, `patchelf`, et la CLI `cargo-tauri` v2.

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri build --bundles deb,appimage
```

Pour Android : Java 17, Android SDK + NDK (`ANDROID_HOME`, `NDK_HOME`), les
cibles Rust Android, puis :

```bash
cargo tauri android init --ci
cargo tauri android build --apk --target aarch64
```

### `dlinkctl` (lecture seule)

```bash
./target/release/dlinkctl info
./target/release/dlinkctl wifi --show-password
./target/release/dlinkctl clients
./target/release/dlinkctl audit
./target/release/dlinkctl all --json
```

Options globales : `--host`, `--user`, `--password`, `--json`, `--show-ids`,
`--show-password`.

---

## Comment ça marche (protocole)

1. **Login** : `POST /login.cgi` avec `uname=admin` et
   `passwd = md5(mot_de_passe)`.
2. Le serveur répond `{"remain": 300}` et pose le cookie `qSessId`.
3. Le JS du navigateur ajoute `DWRLOGGEDID`, `DWRLOGGEDUSER`,
   `DWRLOGGEDTIMEOUT`. **Sans eux : `401`.**
4. **Lecture** : `GET /data.ria?<requête>`.
5. **Écriture** : `GET /data.ria?token=1` pour obtenir l'`authID`, puis
   `POST /webpost.cgi` avec un JSON contenant `CfgType` (ou `FileID`) et
   `authID`.
6. **Upload** : multipart vers `/webupload.cgi` (`WebFUpload` pour le firmware,
   `WebCFGUpload` pour la configuration).
7. Le mot de passe Wi-Fi est *obfusqué* (4 chiffres par caractère) ;
   `decode_passwd()` / `encode_passwd()` reproduisent le firmware. Ce n'est
   **pas** du chiffrement.
8. Le routeur n'accepte **qu'une session admin à la fois** : le contrôleur
   sérialise les appels et met les lectures en cache 5 s.

### Architecture

```
router-cli-rs/
├── src/
│   ├── lib.rs                 # client routeur partagé + helpers
│   ├── main.rs                # CLI dlinkctl (lecture seule)
│   ├── controller/
│   │   ├── mod.rs             # session unique, cache, écritures, audit, blocage MAC
│   │   ├── model.rs           # normalisation et score de sécurité
│   │   ├── demo.rs            # état simulé et écritures simulées
│   │   ├── profiles.rs        # profils multi-routeurs (profiles.json)
│   │   └── api.rs             # routes /api/v1 + service web
│   └── bin/
│       ├── controller.rs      # binaire controller
│       └── server.rs          # ancienne console lecture seule
├── web/                       # interface HTML/CSS/JS
├── src-tauri/                 # application Tauri v2 (Ubuntu + Android)
├── demo/                      # données de démo assainies (embarquées)
├── docs/                      # README, API, CLI, OpenAPI
├── scripts/make_demo.py       # régénère demo/ depuis mirror/ (local)
└── mirror/                    # copie locale du site d'origine (NON versionnée)
```

> `mirror/` contient les données réelles du routeur (IMEI, MAC, clé Wi-Fi
> obfusquée) : il est exclu de Git. Ne le partage pas.

---

## Leçons de cybersécurité

1. **Reconnaissance d'abord** : `192.168.0.1` est une convention, pas une
   certitude → vérifier la passerelle (`ip route`).
2. **Surface d'attaque** : lister les endpoints exposés avant d'agir.
3. **Lire le code client** : le JS révèle le protocole (URL, hash, cookies).
4. **MD5 n'est pas de la protection** : non salé, cassable, *rejouable*
   (pass-the-hash).
5. **HTTP en clair** : identifiants et cookies interceptables sur le Wi-Fi.
6. **Cookies** : `qSessId` imprévisible (bien), mais pas `HttpOnly` (risque
   XSS) et les cookies `DWRLOGGED*` sont forgables → sécurité par obscurité.
7. **WPS activé** : PIN attaquable (brute force / Pixie Dust) → à désactiver.
8. **Firmware ancien** : les CVE publiques s'accumulent → mettre à jour.
9. **Moindre privilège** : désactiver l'admin WAN, la DMZ et l'UPnP inutiles.
10. **Secrets** : pas de mot de passe dans le code, les fichiers versionnés ou
    l'historique du shell. Le contrôleur détient le secret ; le front ne le
    reçoit que sur demande explicite (`?reveal=1`).

---

## Limites connues

- Le déclenchement exact de **ping/traceroute** n'apparaît pas dans le miroir :
  seuls les résultats (`ping_res`, `tracert_res`) sont exposés en lecture.
- La suppression d'une entrée du **filtre MAC** est implémentée au mieux
  (`type: delete`, `keyid0`) ; le firmware peut exiger un format légèrement
  différent.
- Les écritures sont désactivées par défaut et les actions destructrices
  exigent une confirmation : le risque de verrouillage reste volontairement
  limité.
- Le contrôleur ne chiffre pas le segment contrôleur → routeur (HTTP firmware).
