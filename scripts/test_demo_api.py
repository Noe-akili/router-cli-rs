#!/usr/bin/env python3
"""Tests de bout en bout du contrôleur en mode démo (lectures + écritures).

Prérequis :
    ./target/debug/controller --demo --allow-write \
        --bind 127.0.0.1:8788 --data-dir /tmp/dlinkctl-demo --web-dir web

Usage :
    python3 scripts/test_demo_api.py [base_url]
"""

import json
import sys
import urllib.error
import urllib.request

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8788"
fails = []


def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(BASE + path, data=data, method=method)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            return r.status, json.loads(r.read().decode() or "{}")
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw or "{}")
        except Exception:
            return e.code, {"raw": raw}
    except Exception as e:  # noqa: BLE001
        return 0, {"error": str(e)}


def get(path):
    return call("GET", path)[1]


def expect(label, actual, wanted):
    if actual != wanted:
        print(f"FAIL {label}: got {actual!r}, want {wanted!r}")
        fails.append(label)
    else:
        print(f"OK   {label}")


def check(label, cond, detail=""):
    if not cond:
        print(f"FAIL {label} {detail}")
        fails.append(label)
    else:
        print(f"OK   {label}")


def commit(action, payload):
    st, prep = call("POST", f"/api/v1/actions/{action}/prepare")
    if st != 200:
        print(f"FAIL prepare {action}: {st} {prep}")
        fails.append(f"prepare {action}")
        return
    st, res = call(
        "POST",
        f"/api/v1/actions/{action}/commit",
        {"confirm_token": prep.get("confirm_token"), "payload": payload},
    )
    if st != 200:
        print(f"FAIL commit {action}: {st} {res}")
        fails.append(f"commit {action}")


def filter_modes(ov):
    return [str(o.get("mode")) for o in ov["wifi"]["mac_filter"] if isinstance(o, dict)]


# ---------------------------------------------------------------------------
# Wi-Fi
# ---------------------------------------------------------------------------
call("PUT", "/api/v1/wifi/radio", {"enable": False, "channel": 6, "mode": 4, "width": 2})
w = get("/api/v1/wifi")["config"]
expect("wifi.enabled", w["enabled"], False)
expect("wifi.channel", w["channel"], "6")
expect("wifi.mode raw", w["raw"]["wifi"]["AP1"]["bm_wlan_mode"], 4)
expect("wifi.width raw", w["raw"]["wifi"]["AP1"]["ch_width"], 2)
expect("wifi.turn_on raw", str(w["raw"]["wifi"]["WiFi"]["turn_on"]), "0")

commit(
    "wifi.security",
    {
        "ssid": "RoundTrip",
        "hidden": True,
        "security": 3,
        "wpa_auth": 2,
        "passphrase": "motdepasseRT",
        "wep_key": "",
    },
)
w = get("/api/v1/wifi")["config"]
expect("wifi.ssid", w["ssid"], "RoundTrip")
expect("wifi.hidden", w["hidden"], True)
expect("wifi.security", w["security_code"], "3")
expect("wifi.wpa_auth", w["wpa_auth_code"], "2")

call("PUT", "/api/v1/wifi/wps", {"enable": False, "use_pin_mode": 1, "pin": "87654321"})
w = get("/api/v1/wifi")["config"]
expect("wps.enabled", w["wps"]["enabled"], False)
expect("wps.pin", w["wps"]["pin"], "87654321")
expect("wps.use_pin raw", w["raw"]["wifi"]["WPS"]["use_pin_mode"], 1)

call("PUT", "/api/v1/wifi/mac-filter", {"mode": 2})
call("POST", "/api/v1/wifi/mac-filter/entries", {"mac": "aa:bb:cc:dd:ee:11", "type": "white"})
w = get("/api/v1/wifi")["config"]
expect("mac.added", "aa:bb:cc:dd:ee:11" in json.dumps(w["mac_filter"]), True)
key = None
for obj in w["mac_filter"]:
    for k, v in obj.items():
        if v == "aa:bb:cc:dd:ee:11":
            key = k
if key:
    call("DELETE", f"/api/v1/wifi/mac-filter/entries/{key}")
    w = get("/api/v1/wifi")["config"]
    expect("mac.deleted", "aa:bb:cc:dd:ee:11" in json.dumps(w["mac_filter"]), False)
else:
    fails.append("mac.key")

# ---------------------------------------------------------------------------
# Internet / APN
# ---------------------------------------------------------------------------
call(
    "PUT",
    "/api/v1/internet/apn",
    {
        "profile": "APN_0",
        "apn": "rt.example",
        "username": "rtuser",
        "password": "rtpass",
        "auth": 2,
        "pdp_type": 1,
    },
)
apn = get("/api/v1/internet")["apn"]
p0 = next((p for p in apn["profiles"] if p["name"] == "APN_0"), {})
expect("apn.name", p0.get("apn"), "rt.example")
expect("apn.username", p0.get("username"), "rtuser")
expect("apn.auth", p0.get("auth"), "2")
expect("apn.pdp", p0.get("pdp_type"), "1")

call("PUT", "/api/v1/internet/connect-mode", {"auto_connect": False, "roaming": True, "netpref": "7"})
common = get("/api/v1/internet")["apn"]["common"]
expect("common.auto", common.get("auto_conx"), "0")
expect("common.roaming", common.get("roaming_conx"), "1")
expect("common.netpref", common.get("netpref_value"), "7")

# ---------------------------------------------------------------------------
# LAN / pare-feu
# ---------------------------------------------------------------------------
call(
    "PUT",
    "/api/v1/lan",
    {
        "ip": "192.168.1.1",
        "mask": 16,
        "dhcp_enabled": False,
        "start_ip": "192.168.1.10",
        "pool_size": 30,
    },
)
lan = get("/api/v1/lan")["config"]
expect("lan.ip", lan["ip"], "192.168.1.1")
expect("lan.mask", lan["mask"], "16")
expect("lan.dhcp", lan["dhcp_enabled"], False)
expect("lan.start", lan["start_ip"], "192.168.1.10")
expect("lan.pool", lan["pool_size"], "30")

call("PUT", "/api/v1/firewall", {"enabled": False, "policy": 1})
call("PUT", "/api/v1/firewall/dmz", {"enabled": True, "ip": "192.168.1.20"})
call("PUT", "/api/v1/firewall/wan-access", {"allow": 1, "port": 8081})
call("PUT", "/api/v1/firewall/upnp", {"enable": 2})
call("PUT", "/api/v1/firewall/url-filter", {"enabled": True, "keyword": "rt.test"})
fw = get("/api/v1/firewall")["config"]
expect("fw.enabled", fw["enabled"], False)
expect("fw.policy", fw["policy"], "1")
expect("fw.dmz", fw["dmz_enabled"], True)
expect("fw.dmz_ip", fw["dmz_ip"], "192.168.1.20")
expect("fw.wan", fw["wan_v4"], "1")
expect("fw.port", fw["admin_port"], "8081")
expect("fw.upnp", fw["upnp_code"], "2")
uf = get("/api/v1/firewall")["url_filter"]
expect("url.enable", str(uf.get("enable")), "1")
expect("url.keyword", uf.get("keyword"), "rt.test")

call(
    "POST",
    "/api/v1/firewall/port-forward",
    {"index": 3, "ip": "192.168.1.30", "protocol": 17, "port1": 9000, "port2": 9001},
)
pf = get("/api/v1/firewall")["port_forward"]
expect("pf.added", "PF_3" in pf, True)
expect("pf.ip", pf.get("PF_3", {}).get("inn_ip1"), "192.168.1.30")
call("DELETE", "/api/v1/firewall/port-forward/PF_3")
expect("pf.deleted", "PF_3" in get("/api/v1/firewall")["port_forward"], False)

call(
    "POST",
    "/api/v1/firewall/ip-filter",
    {"section": "IPF_2", "src_ip": "10.0.0.5", "dst_ip": "9.9.9.9", "protocol": 6, "enabled": True},
)
ipf = get("/api/v1/firewall")["ip_filter"]
expect("ipf.added", "IPF_2" in ipf, True)
expect("ipf.src", ipf.get("IPF_2", {}).get("src_ip"), "10.0.0.5")
call("DELETE", "/api/v1/firewall/ip-filter/IPF_2")
expect("ipf.deleted", "IPF_2" in get("/api/v1/firewall")["ip_filter"], False)

# ---------------------------------------------------------------------------
# Système
# ---------------------------------------------------------------------------
call("PUT", "/api/v1/system/time", {"date": "2027-01-02 03:04:05"})
dt = get("/api/v1/system")["time"]["datetime"]
expect("time.year", dt.get("year"), "2027")
expect("time.day", dt.get("day"), "2")
expect("time.hour", dt.get("hour"), "3")
call("PUT", "/api/v1/system/time", {"enable": False, "timezone": 3, "server1": "time.test"})
t = get("/api/v1/system")["time"]
expect("ntp.enable", t["SNTP"].get("enable"), False)
expect("ntp.timezone", str(t["SNTP"].get("timezone")), "3")
expect("ntp.server", t["SNTP"].get("server1"), "time.test")

call("PUT", "/api/v1/system/account", {"username": "root2", "login_timeout": 20})
call("PUT", "/api/v1/system/language", {"language": 2})
acc = get("/api/v1/system")["account"]
expect("acc.user", acc.get("username"), "root2")
expect("acc.timeout", acc.get("login_timeout"), "20")
expect("acc.language", acc.get("language"), "2")

call("PUT", "/api/v1/system/power-saving", {"enable": False, "time": 33})
call("PUT", "/api/v1/system/lcd", {"enable": False})
sysv = get("/api/v1/system")
expect("power.enable", sysv["power"]["PWRMGR"].get("enable"), False)
expect("power.time", str(sysv["power"]["PWRMGR"].get("time")), "33")
expect("lcd.enable", sysv["lcd"]["lcd_status"].get("enable"), False)

# ---------------------------------------------------------------------------
# Applications
# ---------------------------------------------------------------------------
before = get("/api/v1/apps")["sms"]
call("POST", "/api/v1/apps/sms/send", {"phones": "+24160000123", "message": "RoundTrip SMS"})
after = get("/api/v1/apps")["sms"]
expect("sms.sent", len(after.get("inbox", [])) >= len(before.get("inbox", [])), True)
call("POST", "/api/v1/apps/ussd/send", {"code": "*777#"})
expect("ussd.response", "*777#" in str(get("/api/v1/apps")["ussd"].get("response")), True)

# ---------------------------------------------------------------------------
# Profils multi-routeurs
# ---------------------------------------------------------------------------
profiles = get("/api/v1/profiles")
check("profiles.list", isinstance(profiles.get("profiles"), list) and profiles["profiles"], profiles)
default_id = profiles["active"]
check("profiles.active", any(p["id"] == profiles["active"] for p in profiles["profiles"]))
check("profiles.no_password_leak", "password" not in json.dumps(profiles["profiles"]).replace("has_password", ""), profiles)

st, res = call(
    "POST",
    "/api/v1/profiles",
    {
        "name": "Bureau Test",
        "host": "10.1.2.3",
        "user": "admin",
        "password": "secret-profil",
        "demo": True,
        "allow_write": True,
    },
)
check("profile.create", st == 200, (st, res))
new_id = res.get("result", {}).get("id", "")
check("profile.create.nopwd", "secret-profil" not in json.dumps(res), res)

st, res = call("PUT", f"/api/v1/profiles/{new_id}", {"name": "Bureau Modifié"})
check("profile.update", st == 200 and res.get("result", {}).get("name") == "Bureau Modifié", (st, res))

st, res = call("POST", f"/api/v1/profiles/{new_id}/activate", {})
check("profile.activate", st == 200 and res.get("result", {}).get("active") == new_id, (st, res))
expect("profile.after_activate", get("/api/v1/profiles").get("active"), new_id)

st, _ = call("PUT", "/api/v1/wifi/radio", {"enable": False, "channel": 6, "mode": 4, "width": 2})
expect("write.on_new_profile", st, 200)

st, res = call(
    "POST",
    "/api/v1/profiles",
    {
        "name": "Lecture seule",
        "host": "10.1.2.3",
        "user": "admin",
        "password": "secret-profil",
        "demo": True,
        "allow_write": False,
    },
)
ro_id = res.get("result", {}).get("id", "")
st, res = call("POST", f"/api/v1/profiles/{ro_id}/activate", {})
check("profile.ro_activate", st == 200 and res.get("result", {}).get("meta", {}).get("allow_write") is False, (st, res))
st, _ = call("PUT", "/api/v1/wifi/radio", {"enable": False, "channel": 6, "mode": 4, "width": 2})
expect("write_on_ro_rejected", st, 403)

st, _ = call("DELETE", f"/api/v1/profiles/{ro_id}")
expect("profile.delete_active_refused", st, 400)

st, _ = call("POST", f"/api/v1/profiles/{default_id}/activate", {})
expect("profile.back_to_default", st, 200)
for pid in (new_id, ro_id):
    st, _ = call("DELETE", f"/api/v1/profiles/{pid}")
    expect(f"profile.delete.{pid}", st, 200)

# ---------------------------------------------------------------------------
# Blocage / déblocage MAC
# ---------------------------------------------------------------------------
ov = get("/api/overview")
mac = ov["clients"]["items"][0]["mac"]
check("block.mac_found", bool(mac), ov["clients"])

st, res = call("POST", "/api/v1/wifi/mac-filter/block", {"mac": mac})
check("block.ok", st == 200 and res.get("result", {}).get("mode") == 2, (st, res))
ov = get("/api/overview")
check("block.in_list", mac.lower() in json.dumps(ov["wifi"]["mac_filter"]).lower(), ov["wifi"]["mac_filter"])
check("block.mode2", "2" in filter_modes(ov), filter_modes(ov))

st, res = call("POST", "/api/v1/wifi/mac-filter/block", {"mac": mac})
check("block.idempotent", st == 200 and res.get("result", {}).get("already") is True, (st, res))

st, _ = call("POST", "/api/v1/wifi/mac-filter/block", {"mac": "pas-une-mac"})
expect("block.invalid_mac", st, 400)

st, _ = call("POST", "/api/v1/wifi/mac-filter/unblock", {"mac": mac})
expect("unblock.ok", st, 200)
ov = get("/api/overview")
check("unblock.removed", mac.lower() not in json.dumps(ov["wifi"]["mac_filter"]).lower(), ov["wifi"]["mac_filter"])
check("unblock.mode0", "0" in filter_modes(ov), filter_modes(ov))

print("\nFAILS:", fails if fails else "none")
sys.exit(1 if fails else 0)
