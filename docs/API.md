# API `controller` — référence

Base : `http://127.0.0.1:8787/api/v1`

Toutes les requêtes et réponses sont en JSON (`Content-Type: application/json`),
sauf les uploads de fichiers (octets bruts, voir plus bas).

Le contrôleur traduit chaque appel en requêtes du protocole du firmware
(`data.ria`, `webpost.cgi` + `authID`, `webupload.cgi`). Les clients n'ont
jamais besoin de connaître ce protocole.

---

## Conventions

### Succès d'écriture

Toutes les routes d'écriture renvoient :

```json
{ "ok": true, "result": { "cmd_status": "Success" } }
```

Si le firmware répond `cmd_status: "Fail"`, le contrôleur renvoie une erreur
`502` au lieu d'un faux succès. En mode démo, `result` contient aussi
`"demo": true`.

### Double verrou d'écriture

Une écriture n'est acceptée que si **les deux** conditions sont réunies :

1. le contrôleur a été lancé avec `--allow-write` (`meta.writes_permitted`) ;
2. le profil de routeur actif autorise les écritures (`profile.allow_write`).

`meta.allow_write` vaut `writes_permitted && profil.allow_write`. Sans
`--allow-write`, aucun profil ne peut écrire, même avec `allow_write: true`.

### Secrets et `reveal`

Par défaut, les mots de passe, PIN, clés Wi-Fi, IMEI et IMSI sont masqués
(`***`, `0000*******0000`). Les endpoints de lecture concernés acceptent
`?reveal=1` pour renvoyer la valeur en clair :

- `GET /state?reveal=1`
- `GET /system/info?reveal=1`

Les autres routes ne révèlent jamais de secret.

### Erreurs

```json
{
  "error": {
    "code": 403,
    "message": "écritures désactivées : relance le contrôleur avec --allow-write"
  }
}
```

| Code | Signification |
|---|---|
| `400` | charge utile invalide, champ requis manquant, action inconnue |
| `401` | session routeur expirée/refusée |
| `403` | écritures désactivées, jeton de confirmation invalide/expiré |
| `502` | erreur réseau ou réponse inattendue du routeur |
| `500` | erreur interne du contrôleur |

### Mode démo

`GET /health` et `GET /meta` indiquent `"mode": "demo" | "live"`. En démo,
aucun paquet n'est envoyé au routeur et les écritures modifient l'état simulé
en mémoire.

---

## Santé et session

### `GET /health`

```json
{
  "status": "ok",
  "mode": "demo",
  "host": "192.168.0.1",
  "allow_write": true,
  "version": "controller/1"
}
```

### `GET /meta`

Métadonnées du contrôleur : `mode`, `host`, `user`, `allow_write` (écritures
effectivement possibles sur le profil actif), `writes_permitted` (flag maître
`--allow-write`), `api`, `generated_at` (epoch secondes).

### `GET /session`

```json
{ "meta": { "...": "..." }, "authenticated": true }
```

### `POST /session/login`

Force une nouvelle connexion au routeur. Utile après une expiration.

### `POST /session/logout`

Ferme la session routeur et vide le cache. Le contrôleur se reconnectera à la
prochaine lecture.

---

## État agrégé et audit

### `GET /state`

Objet complet :

```json
{
  "meta": { "mode": "demo", "host": "192.168.0.1", "...": "..." },
  "system": {
    "info": { "model": "DWR-932C", "firmware": "01.08.DME", "...": "..." },
    "account": { "username": "admin", "login_timeout": "300", "...": "..." },
    "time": { "...": "..." },
    "firmware": { "...": "..." },
    "power": { "...": "..." },
    "lcd": { "...": "..." },
    "logs": { "...": "..." },
    "uptime": null
  },
  "wifi": {
    "config": {
      "ssid": "Wifi",
      "enabled": true,
      "channel": "1",
      "hidden": false,
      "security_code": "3",
      "wpa_auth_code": "5",
      "wpa_passphrase": "***",
      "password_masked": "*********",
      "wps": { "enabled": true, "pin": "..." },
      "mac_filter": [ { "mode": "2" } ],
      "raw": { "...": "..." }
    },
    "clients": { "count": 3, "items": [ { "name": "…", "mac": "…", "ip": "…" } ] },
    "wps": { "...": "..." }
  },
  "internet": {
    "status": { "quota_enabled": true, "data_total_mb": "…", "...": "…" },
    "apn": { "profiles": [ "...": "..." ], "common": {}, "plmn": {}, "modem": {} },
    "sim": { "...": "..." },
    "operators": { "...": "..." },
    "operator_list": { "plmn_state": "0", "plmnlist": [ { "opname": "…", "mcc": "…", "mnc": "…", "rat": "8" } ] }
  },
  "lan": {
    "config": { "ip": "192.168.0.1", "mask": "24", "dhcp_enabled": true, "...": "..." },
    "leases": { "count": 3, "items": [ "..." ] }
  },
  "firewall": {
    "config": {
      "enabled": true, "policy": "0", "dmz_enabled": false, "dmz_ip": "",
      "wan_v4": "0", "wan_v6": "0", "admin_port": "80", "upnp_code": "2",
      "nat_type": "…", "url_filter": {}, "raw": {}
    },
    "url_filter": {},
    "port_forward": { "META": {}, "PF_0": {} },
    "ip_filter": { "META": {} }
  },
  "applications": {
    "sms": { "inbox": [], "drafts": [], "capacity": {}, "raw_inbox": {}, "raw_drafts": {} },
    "ussd": { "state": "idle", "response": "" },
    "diagnostics": { "ping": {}, "traceroute": {} }
  },
  "audit": { "score": 54, "grade": "D", "findings": [], "counts": {} }
}
```

Chaque sous-objet contient souvent une clé `raw` : la réponse brute du
firmware, pour les champs non normalisés.

### `GET /audit`

```json
{
  "meta": { "...": "..." },
  "audit": {
    "score": 54,
    "grade": "D",
    "findings": [
      { "severity": "eleve", "title": "Mot de passe administrateur faible", "detail": "…", "advice": "…" }
    ],
    "counts": { "critique": 0, "eleve": 3, "moyen": 2, "info": 1 }
  }
}
```

Sévérités : `critique`, `eleve`, `moyen`, `info`. Notes : `A` à `E`.

---

## Lectures par domaine

Toutes ces routes renvoient un objet avec `meta` et la clé du domaine.

| Route | Clé renvoyée | Contenu |
|---|---|---|
| `GET /system` | `info`, `account`, `time`, `firmware`, `power`, `lcd`, `logs` | vue système |
| `GET /system/info` | `info`, `account` | appareil et compte (accepte `?reveal=1`) |
| `GET /system/logs` | `logs` | journal système |
| `GET /system/time` | `time` | date et SNTP |
| `GET /system/firmware` | `firmware` | version et état de mise à jour |
| `GET /wifi` | `config`, `clients`, `wps` | Wi-Fi complet |
| `GET /wifi/clients` | `clients` | appareils associés |
| `GET /wifi/wps` | `wps` | état WPS |
| `GET /internet` | `status`, `apn`, `sim`, `operators` | 4G/SIM |
| `GET /internet/status` | `status` | réseau et quota |
| `GET /internet/apn` | `apn` | profils APN |
| `GET /internet/sim` | `sim` | informations SIM |
| `GET /internet/usage` | `usage` | consommation (alias de `status`) |
| `GET /internet/operators` | `operators`, `operator_list` | réseaux/PLMN et réseaux scannés |
| `GET /lan` | `config`, `leases` | LAN et DHCP |
| `GET /lan/leases` | `leases` | baux DHCP = clients |
| `GET /firewall` | `config`, `url_filter`, `port_forward`, `ip_filter` | pare-feu complet |
| `GET /firewall/port-forward` | `port_forward` | redirections de ports |
| `GET /firewall/ip-filter` | `ip_filter` | filtres IP |
| `GET /firewall/url-filter` | `url_filter` | filtres URL |
| `GET /apps` | `sms`, `ussd`, `diagnostics` | applications |
| `GET /apps/sms` | `sms` | boîte de réception, brouillons, capacité |
| `GET /apps/ussd` | `ussd` | état et réponse USSD |
| `GET /apps/diagnostics` | `ping`, `traceroute` | derniers résultats |
| `GET /journal?limit=200` | `entries`, `total` | journal d'audit du contrôleur |

Exemple :

```bash
curl -s http://127.0.0.1:8787/api/v1/wifi | jq '.config | {ssid, enabled, channel, security_code}'
```

---

## Actions à confirmation

### `POST /actions/{action}/prepare`

Actions valides : `system.reboot`, `system.factory-reset`, `wifi.security`.

```json
{
  "confirm_token": "0ec8625bf0b00014cfa2b814f83127b2",
  "action": "system.reboot",
  "warning": "Le routeur va redémarrer et couper le réseau quelques minutes.",
  "expires_in_seconds": 120
}
```

Le jeton est à usage unique et expire après 120 s.

### `POST /actions/{action}/commit`

```json
{ "confirm_token": "…", "payload": { } }
```

`payload` n'est utilisé que pour `wifi.security` (même corps que
`PUT /wifi/security` sans le jeton). Pour un redémarrage ou un reset, il est
facultatif.

Alternative : appeler directement la route de l'action avec le jeton :

```bash
curl -X POST http://127.0.0.1:8787/api/v1/system/reboot \
  -H 'Content-Type: application/json' \
  -d '{"confirm_token":"<jeton>"}'
```

---

## Écritures Wi-Fi

### `PUT /wifi/radio`

```json
{ "enable": true, "channel": 1, "mode": 2, "width": 1 }
```

- `enable` : radio allumée/éteinte.
- `channel` : canal (1–13 selon firmware).
- `mode` : mode 802.11 (2 = 2,4 GHz n).
- `width` : largeur de canal (1 = 20 MHz, 2 = 40 MHz).

### `PUT /wifi/security`

Action sensible : **`confirm_token` obligatoire** (via
`POST /actions/wifi.security/prepare`).

```json
{
  "confirm_token": "…",
  "ssid": "Maison 5G",
  "hidden": false,
  "security": 3,
  "wpa_auth": 5,
  "passphrase": "phrase-de-passe",
  "wep_key": "",
  "wep_key_index": 0
}
```

Le SSID et les clés sont encodés par le contrôleur exactement comme le
JavaScript du firmware (`encodeURIComponent`, `encode_passwd`).

### `PUT /wifi/wps`

```json
{ "enable": true, "use_pin_mode": 1, "pin": "12345670" }
```

Tous les champs sont facultatifs : seuls ceux fournis sont envoyés.

### `POST /wifi/wps/start`

```json
{ "mode": "pbc" }
```

ou

```json
{ "mode": "pin", "pin": "12345670" }
```

### `POST /wifi/wps/stop`

Arrête la session WPS en cours.

### `POST /wifi/password/generate`

Demande au firmware une clé WPA2 aléatoire (14 caractères dans le retour du
firmware). En démo, une clé est générée et stockée.

### `PUT /wifi/mac-filter`

```json
{ "mode": 2 }
```

`0` = désactivé, `2` = filtrage actif. Les entrées `x_macN` sont en liste
noire (bloquées), les entrées `o_macN` en liste blanche.

### `POST /wifi/mac-filter/entries`

```json
{ "mac": "AA:BB:CC:DD:EE:FF", "type": "white", "keyid": "o_mac1" }
```

`type` : `white` (défaut) ou `black`. `keyid` est facultatif ; le contrôleur en
génère un si absent.

### `DELETE /wifi/mac-filter/entries/{key}`

Supprime l'entrée identifiée par `key` (`o_macN` / `x_macN`).

### `POST /wifi/mac-filter/block`

```json
{ "mac": "AA:BB:CC:DD:EE:FF" }
```

Bloque un appareil : ajoute une entrée `x_macN` en liste noire et active le
filtrage MAC (`mode: 2`). Idempotent si l'adresse est déjà dans la liste noire
(`already: true`). Une MAC invalide renvoie `400`.

```json
{ "ok": true, "result": { "key": "x_mac1", "mac": "aa:bb:cc:dd:ee:ff", "mode": 2, "already": false } }
```

### `POST /wifi/mac-filter/unblock`

```json
{ "mac": "AA:BB:CC:DD:EE:FF" }
```

Retire l'adresse de la liste noire. Si la liste noire devient vide, le filtrage
MAC est désactivé (`mode: 0`).

---

## Écritures Internet / SIM

### `PUT /internet/apn`

```json
{
  "profile": "APN_0",
  "type": 0,
  "apn": "internet",
  "username": "",
  "password": "",
  "auth": 0,
  "pdp_type": 0
}
```

`profile` est la clé du firmware (`APN_0`, `APN_1`, …). Les champs texte sont
URI-encodés comme le fait le site.

### `PUT /internet/connect-mode`

```json
{ "auto_connect": true, "roaming": false, "netpref": "0" }
```

### `POST /internet/connect`

```json
{ "interface": "lte" }
```

### `POST /internet/disconnect`

```json
{ "interface": "lte" }
```

### `POST /internet/usage/reset`

Remet à zéro les compteurs de consommation du firmware.

### `POST /internet/operators/scan`

Lance un balayage des réseaux (PLMN). Le résultat se lit via
`GET /internet/operators`.

### `PUT /internet/operator`

```json
{ "sel_mode": 1, "name": "Airtel", "mcc": 616, "mnc": 1, "rat": "0x02" }
```

`sel_mode` : `0` automatique, `1` manuel.

### `POST /internet/sim/pin`

```json
{ "action": "unlock", "pin": "1234" }
```

| `action` | Effet |
|---|---|
| `enable` | active la demande de PIN |
| `disable` | désactive la demande de PIN |
| `unlock` | déverrouille la SIM |
| `unblock` | débloque avec `puk` |
| `change` | change le PIN (`pin` + `new_pin`) |

Champs associés : `pin`, `puk`, `new_pin`.

---

## Écritures LAN et pare-feu

### `PUT /lan`

```json
{ "ip": "192.168.0.1", "mask": 24, "dhcp_enabled": true, "start_ip": "192.168.0.100", "pool_size": 50 }
```

### `PUT /firewall`

```json
{ "enabled": true, "policy": 0 }
```

`policy` : politique par défaut du firmware (`0` = accepter, `1` = refuser).

### `PUT /firewall/dmz`

```json
{ "enabled": false, "ip": "192.168.0.2" }
```

### `PUT /firewall/wan-access`

```json
{ "allow": 0, "port": 80 }
```

`allow` : `0` fermé, `1` autorisé depuis le WAN.

### `PUT /firewall/upnp`

```json
{ "enable": 0 }
```

### `POST /firewall/port-forward`

```json
{ "index": 0, "ip": "192.168.0.2", "protocol": 6, "port1": 8080, "port2": 8080 }
```

`protocol` : `6` TCP, `17` UDP. `index` choisit la section `PF_{index}`.

### `DELETE /firewall/port-forward/{tag}`

Supprime la redirection `tag` (ex. `PF_0`).

### `POST /firewall/ip-filter`

```json
{
  "section": "IPF_0",
  "src_ip": "192.168.0.0",
  "src_ip_subnet": "255.255.255.0",
  "dst_ip": "0.0.0.0",
  "dst_ip_subnet": "255.255.255.255",
  "src_port1": 0, "src_port2": 0,
  "dst_port1": 0, "dst_port2": 0,
  "protocol": 0,
  "enabled": true
}
```

### `DELETE /firewall/ip-filter/{tag}`

Supprime le filtre `tag` (ex. `IPF_0`).

### `PUT /firewall/url-filter`

```json
{ "enabled": true, "keyword": "adult,malware" }
```

Les mots-clés sont séparés par des virgules ; chacun est URI-encodé avant
envoi.

---

## Écritures système

### `PUT /system/time`

Deux modes :

```json
{ "date": "2026-12-09 16:30:00" }
```

ou synchronisation SNTP :

```json
{
  "enable": 1, "timezone": 1, "update_period": 1,
  "server1": "pool.ntp.org", "server2": "", "server3": "",
  "daylight_enable": 0,
  "daylight_start_m": 3, "daylight_start_w": 0,
  "daylight_end_m": 10, "daylight_end_w": 0
}
```

### `PUT /system/account`

```json
{ "username": "admin", "password": "nouveau-mot-de-passe", "login_timeout": 300 }
```

Le mot de passe est obfusqué avec `encode_passwd` avant envoi. Changer le mot
de passe peut invalider la session courante : le contrôleur se reconnecte avec
l'ancien secret, donc préfère une modification suivie d'un redémarrage du
contrôleur avec le nouveau mot de passe.

### `PUT /system/language`

```json
{ "language": 1 }
```

### `PUT /system/power-saving`

Envoie les champs fournis avec `CfgType=pwr_manag` (ex. `enable`, `time`).

### `PUT /system/lcd`

Envoie les champs fournis avec `CfgType=lcd_status` (ex. `enable`).

### `POST /system/backup`

Demande une sauvegarde de la configuration (`sms` + `router`). La réponse du
firmware dépend du modèle ; le contrôleur la retransmet telle quelle.

### `POST /system/reboot`

Action sensible :

```json
{ "confirm_token": "…" }
```

### `POST /system/factory-reset`

Action sensible :

```json
{ "confirm_token": "…" }
```

Toute la configuration est perdue.

### `POST /system/firmware/upload`

Upload binaire (pas de JSON). En-têtes :

```
Content-Type: application/octet-stream
X-Filename: firmware.bin
```

Corps : contenu brut du firmware. Le contrôleur construit le multipart
`WebFUpload` attendu par `/webupload.cgi`.

```bash
curl -X POST http://127.0.0.1:8787/api/v1/system/firmware/upload \
  -H 'X-Filename: firmware.bin' \
  --data-binary @firmware.bin
```

### `POST /system/restore`

Même mécanisme, champ `WebCFGUpload` :

```bash
curl -X POST http://127.0.0.1:8787/api/v1/system/restore \
  -H 'X-Filename: config.sav' \
  --data-binary @config.sav
```

---

## Applications

### `POST /apps/sms/send`

```json
{ "phones": ["+24160000000"], "message": "Bonjour" }
```

`phones` peut aussi être une chaîne séparée par des virgules, ou le champ
`phone`.

### `DELETE /apps/sms/{tag}`

Supprime un SMS de la boîte de réception (`tag` fourni par la lecture).

### `POST /apps/sms/drafts`

Enregistre ou met à jour un brouillon. Sans `tag`, crée un brouillon ; avec
`tag`, remplace le brouillon existant.

```json
{ "phones": "+24160000000", "message": "À envoyer plus tard", "tag": "draft1" }
```

### `DELETE /apps/sms/drafts/{tag}`

Supprime un brouillon.

### `POST /apps/sms/{tag}/read`

Marque le SMS comme lu.

### `POST /apps/ussd/send`

```json
{ "code": "*123#" }
```

La réponse arrive dans `GET /apps/ussd`.

### `POST /apps/ussd/cancel`

Annule la session USSD en cours.

---

## Profils de routeurs

Le contrôleur gère plusieurs routeurs enregistrés dans
`<data-dir>/profiles.json` (mode `0600`). Un seul profil est actif à la fois :
l'activer réinitialise la session et le cache du contrôleur. Les mots de passe
ne sont jamais renvoyés par l'API (`has_password` uniquement).

### `GET /profiles`

```json
{
  "meta": { "...": "..." },
  "active": "default",
  "profiles": [
    {
      "id": "default", "name": "Routeur 192.168.0.1", "host": "192.168.0.1",
      "user": "admin", "demo": false, "allow_write": true,
      "has_password": true, "active": true
    }
  ]
}
```

### `POST /profiles`

```json
{
  "name": "Bureau", "host": "192.168.0.2", "user": "admin",
  "password": "…", "demo": false, "allow_write": true
}
```

L'`id` est dérivé du nom. `demo: true` crée un profil simulé sans mot de passe
requis. `allow_write` ne peut que restreindre : le flag `--allow-write` reste
obligatoire.

### `PUT /profiles/{id}`

Met à jour les champs fournis (`name`, `host`, `user`, `password`, `demo`,
`allow_write`). Un mot de passe absent conserve l'ancien. Si le profil est
actif, la session est réinitialisée.

### `DELETE /profiles/{id}`

Supprime un profil inactif. Le profil actif et le dernier profil restant ne
peuvent pas être supprimés.

### `POST /profiles/{id}/activate`

Active un profil et renvoie :

```json
{
  "ok": true,
  "result": {
    "ok": true,
    "active": "bureau",
    "profile": { "id": "bureau", "name": "Bureau", "host": "192.168.0.2", "...": "..." },
    "meta": { "...": "..." },
    "writes_permitted": true
  }
}
```

Un profil live sans mot de passe est refusé (`400`). L'`id` inconnu renvoie
également `400`. La suppression du profil actif ou du dernier profil renvoie
`400`.

---

## Compatibilité ancien front

Ces routes sont conservées pour l'interface historique :

| Route | Équivalent |
|---|---|
| `GET /api/health` | `/api/v1/health` |
| `GET /api/overview` | agrégat à plat (dashboard) |
| `GET /api/audit` | `/api/v1/audit` |
| `GET /api/info?reveal=1` | `/api/v1/system/info` |
| `GET /api/wifi?reveal=1` | `wifi` à plat avec `password` |
| `POST /api/logout` | `/api/v1/session/logout` |

Pour tout nouveau client, utilise `/api/v1`.

---

## Journal d'audit

### `GET /journal?limit=200`

Renvoie les dernières entrées du journal local (limit entre 1 et 2000, défaut 200) :

```json
{
  "meta": { "...": "..." },
  "total": 34,
  "entries": [
    { "ts": 1796827615, "action": "write.wifi_ap", "detail": { "payload": { "CfgType": "wifi_ap" }, "result": { "cmd_status": "Success" } } }
  ]
}
```

Fichier source : `<data-dir>/controller-audit.log`, une ligne JSON par écriture :

```json
{"ts":1796827615,"action":"write.wifi_ap","detail":{"payload":{"CfgType":"wifi_ap","AP1":{}},"result":{"cmd_status":"Success"}}}
```

Les clés contenant `pass`, `pin`, `secret`, `wep_key` ou `keyword` sont
remplacées par `***`.
