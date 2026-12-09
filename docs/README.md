# `controller` — passerelle de contrôle du routeur D-Link DWR-932C

`controller` est un binaire Rust unique qui reproduit **toutes** les
fonctionnalités du site interne du routeur (`http://192.168.0.1`) et les expose
de deux manières :

1. une **API HTTP/JSON** versionnée (`/api/v1`) que n'importe quel
   langage/système peut piloter ;
2. une **interface web riche** servie par le même binaire.

Le contrôleur est le **seul** à parler au routeur. Il détient l'unique session
administrateur, sérialise les appels, met les lectures en cache 5 secondes et
journalise les écritures. Les autres applications ne doivent jamais contacter
le routeur directement.

```
Navigateur / scripts / SDK  ──HTTP──▶  controller  ──HTTP──▶  192.168.0.1
                                      (session unique,
                                       garde-fous, audit)
```

> ⚠️ **Légalité** : n'utilise cet outil que sur un équipement qui t'appartient
> ou pour lequel tu disposes d'une autorisation écrite.

---

## Démarrage rapide

```bash
cd ~/Projects/router-cli-rs
cargo build --release

# 1) Essai sans routeur : état simulé, écritures simulées
./target/release/controller --demo --allow-write

# 2) Routeur réel (connecté au Wi-Fi du routeur)
./target/release/controller \
  --host 192.168.0.1 --user admin --password '<mot-de-passe>' \
  --allow-write
```

L'interface et l'API sont alors disponibles sur <http://127.0.0.1:8787>.

### Pourquoi `--allow-write` ?

Les écritures sont **désactivées par défaut**. Sans ce drapeau, toutes les
routes de modification répondent `403` : le contrôleur reste un simple
observateur. Une fois activées, les actions destructrices (redémarrage,
réinitialisation usine, changement de sécurité Wi-Fi) exigent en plus un
**jeton de confirmation**.

### Mode démo

`--demo` remplace le routeur par un état simulé (`demo/*.json`, données
assainies : IMEI/IMSI à zéro, MAC et clé Wi-Fi fictives). Les écritures sont
appliquées à cet état en mémoire : idéal pour développer l'interface ou un
client sans risquer de verrouiller le routeur.

---

## Concepts

### Une route, un contrôleur

Chaque domaine du routeur possède son propre module/handler :

| Domaine | Préfixe API | Contenu |
|---|---|---|
| Système | `/api/v1/system` | appareil, compte, langue, heure/SNTP, firmware, alimentation, LCD, journaux, sauvegarde, redémarrage, reset |
| Wi-Fi | `/api/v1/wifi` | radio, SSID/sécurité, WPS, filtre MAC, clients |
| Internet 4G | `/api/v1/internet` | statut, APN, SIM/PIN, opérateurs/PLMN, consommation |
| Réseau local | `/api/v1/lan` | adresse LAN, DHCP, baux |
| Pare-feu | `/api/v1/firewall` | pare-feu, DMZ, accès WAN, UPnP, redirections de ports, filtres IP/URL |
| Applications | `/api/v1/apps` | SMS, USSD, diagnostics (ping/traceroute) |
| Audit | `/api/v1/audit`, `/api/v1/state` | score de sécurité, secrets masqués, état agrégé |

### État agrégé

`GET /api/v1/state` renvoie un objet unique regroupant tous les domaines
(`system`, `wifi`, `internet`, `lan`, `firewall`, `applications`, `audit`).
C'est la vue la plus simple pour un tableau de bord. Les sous-ressources
(`/wifi`, `/internet`, …) existent pour ne recharger qu'un domaine.

Les secrets (mots de passe, PIN, IMEI/IMSI, clés Wi-Fi) sont **masqués par
défaut**. Ils ne sont révélés qu'avec `?reveal=1`, et seulement pour les
endpoints de lecture concernés.

### Confirmation des actions sensibles

```bash
# 1. préparer : renvoie un jeton valable 120 s
curl -X POST http://127.0.0.1:8787/api/v1/actions/system.reboot/prepare

# 2. exécuter avec le jeton
curl -X POST http://127.0.0.1:8787/api/v1/system/reboot \
  -H 'Content-Type: application/json' \
  -d '{"confirm_token":"<jeton>"}'
```

Actions concernées : `system.reboot`, `system.factory-reset`, `wifi.security`.
Un jeton est à usage unique et lié à l'action.

### Journal d'audit

Chaque écriture (réussie ou non) est ajoutée à
`<data-dir>/controller-audit.log` au format JSON Lines. Les champs sensibles
(`passwd`, `password`, `pin`, `wep_key`, …) sont remplacés par `***` avant
écriture.

---

## Options

| Option | Défaut | Rôle |
|---|---|---|
| `--host` | `192.168.0.1` (env `DLINK_HOST`) | adresse du routeur |
| `--user` | `admin` (env `DLINK_USER`) | identifiant admin |
| `--password` | `DLINK_PASSWORD` (obligatoire en live) | mot de passe admin |
| `--bind` | `127.0.0.1:8787` | adresse d'écoute du contrôleur |
| `--demo` | off | état simulé, aucun paquet vers le routeur |
| `--allow-write` | off | autorise les écritures |
| `--web-dir` | `web` | répertoire de l'interface |
| `--data-dir` | `data` | journal d'audit |

Détails et exemples : [CLI.md](CLI.md).

---

## Sécurité

- Écoute **localhost** par défaut. Ne mets pas `0.0.0.0` sans comprendre que
  toute personne du réseau pourrait lire/réécrire la configuration du routeur.
- Le contrôleur détient le mot de passe admin : protège son répertoire de
  données et son accès HTTP.
- L'interface du routeur est en HTTP : les secrets circulent en clair sur le
  Wi-Fi. Le contrôleur ne peut pas chiffrer ce segment.
- Une seule session admin existe sur le firmware : ne lance pas deux
  contrôleurs en parallèle sur le même routeur.

---

## Documentation détaillée

- [API.md](API.md) — référence complète des routes, corps et erreurs.
- [CLI.md](CLI.md) — options du binaire et exemples.
- [openapi.yaml](openapi.yaml) — spécification OpenAPI 3 (génération de SDK).

Les anciens binaires `dlinkctl` (CLI lecture seule) et `server` (console web
lecture seule) restent disponibles, mais `controller` les remplace pour toute
opération d'écriture.
