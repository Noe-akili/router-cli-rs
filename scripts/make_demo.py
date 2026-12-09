#!/usr/bin/env python3
"""Génère des données de démo assainies à partir du miroir capturé.

Usage : python3 scripts/make_demo.py
"""
import json
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MIRROR = os.path.join(ROOT, "mirror", "api")
OUT = os.path.join(ROOT, "demo")
os.makedirs(OUT, exist_ok=True)


def encode_passwd(text: str) -> str:
    """Inverse de decode_passwd du firmware D-Link."""
    out = []
    for ch in text:
        code = str(ord(ch))
        if len(code) == 2:
            prefix, last = "0" + code[0], code[1]
        else:
            prefix, last = code[0] + code[1], code[2]
        d = int(last)
        # decode : tag '4' => chiffre = val - 8 ; tag '5' => chiffre = val + 2
        if d <= 1:
            tag, val = "4", d + 8
        else:
            tag, val = "5", d - 2
        out.append(prefix + tag + str(val))
    return "".join(out)


def load(name):
    with open(os.path.join(MIRROR, name + ".json")) as fh:
        return json.load(fh)


def dump(name, obj):
    with open(os.path.join(OUT, name + ".json"), "w") as fh:
        json.dump(obj, fh, indent=2, ensure_ascii=False)
    print("demo/" + name + ".json")


# Vérifie l'encodeur sur la valeur capturée
assert encode_passwd("CabinePub") == load("wifi_cfg")["wifi"]["AP1"]["wpa_passphrase"]
print("encodeur OK : CabinePub ->", encode_passwd("CabinePub"))

info = load("about_sys")
info.update({
    "imei": "000000000000000",
    "imsi": "000000000000000",
    "lan_mac": "00:11:22:33:44:55",
    "fullsn": "DEMO0000000",
    "my_number": "",
})
dump("info", info)

wifi = load("wifi_cfg")
wifi["wifi"]["AP1"]["ssid"] = "Wifi"
wifi["wifi"]["AP1"]["wpa_passphrase"] = encode_passwd("DemoWifi2026")
wifi["wifi"]["AP1"]["wep_key"] = ""
wifi["wifi"]["WPS"]["enable"] = "1"
wifi["wifi"]["WPS"]["enrollee_pin"] = "12345670"
dump("wifi", wifi)

clients = {
    "wifi": wifi["wifi"],
    "WiFi_2.4G_clilist_num": "3",
    "client_num": "3",
    "clilist": [
        {"mac": "00:11:22:33:44:55", "ip": "192.168.0.2", "leasetm": "100",
         "hname": "Akili-PC", "remark_name": "", "conntm": "129"},
        {"mac": "AA:BB:CC:DD:EE:01", "ip": "192.168.0.3", "leasetm": "95",
         "hname": "iPhone-de-Darling", "remark_name": "", "conntm": "3420"},
        {"mac": "AA:BB:CC:DD:EE:02", "ip": "192.168.0.5", "leasetm": "80",
         "hname": "TV-Salon", "remark_name": "", "conntm": "88400"},
    ],
}
dump("clients", clients)

dump("lan", load("lan"))
dump("apn", load("apn"))
dump("status", load("nwstat"))
dump("firewall", load("firewall"))

account = load("device")
account["DEVICE"]["web_usrname"] = "admin"
account["DEVICE"]["web_passwd"] = encode_passwd("admin123")
dump("account", account)

print("\nTerminé.")
