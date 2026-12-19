# Ledblok: pixeldisplay in het rack

Het ledblok van de Action is een **iPixel Color-pixeldisplay van 32×32** (BLE-naam `LED_BLE_EB68172B`,
MAC `58:FA:EB:68:17:2B`, apparaattype `0x81`). Het hangt in het serverrack en wordt via Bluetooth aangestuurd vanaf de
CoreMP135 (adapter `hci0`, TP-Link UB500). **Eigen voeding** voor het blok: aan de USB-hub van de CoreMP135 trok
het samen met de RTL-SDR te veel stroom (hub-resets, zie `docs/WEBSDR.md` in de homelab-repo). Programma: deze repo (Rust), dienst `ledblok` op de CoreMP135.

## Wat het toont

**Statusscherm** (normaal):
```
08:37        tijd
wo  4/11     datum
■ ■ ■ ■ ■ ■  servers: groen = bereikbaar, rood = weg, grijs = nog onbekend
100%   42W   UPS: accu en vermogen (oranje = op accu)
▬▬▬▬▬▬▬▬     accubalk
```
De blokjes van links naar rechts: **bee**, **slachtedyk**, **hetzner**, **ha**, **surrealdb**, **pbs** (TCP-check elke
30 s op de Proxmox-poort 8006, HA :80, SurrealDB :8000 en PBS :8007; instelbaar met `LEDBLOK_SERVERS`, max. 6).

**Lichtkrant** (gekleurde kop + schuivende tekst) bij:
| Gebeurtenis | Kop | Hoe lang |
|---|---|---|
| server wordt onbereikbaar | rood `!!` | 1 min |
| UPS gaat op accu / stroom terug | oranje / groen `UPS` | 2 min / 20 s |
| P2000-melding in Súdwest-Fryslân (`LEDBLOK_GEMEENTEN`) | `BRW` rood, `AMBU` geel, `POL` blauw | 3 min (prio 1) / 1,5 min |
| eigen tekst vanuit HA | – | 2 min |

P2000 komt uit `p2000/verrijkt` (zie [p2000: docs/P2000-WEB.md](https://github.com/phendriksnl/p2000/blob/main/docs/P2000-WEB.md));
UPS uit `ups/*/status` van de decoder ([p2000: docs/DECODER.md](https://github.com/phendriksnl/p2000/blob/main/docs/DECODER.md#ups-apc-back-ups-be850g2)).

## Bediening

**Home Assistant** (MQTT-discovery, apparaat "Ledblok rack"):
- `light.ledblok_rack_scherm`: aan/uit en helderheid (0–100);
- `text.ledblok_rack_tekst`: tekst als lichtkrant;
- `select.ledblok_rack_modus`: `status` (eigen statusscherm) of `klok` (ingebouwde klok van het blok);
- `binary_sensor.ledblok_rack_verbonden`.

**Scripts** (aantikken in de app, of als scène in Google): `script.ledblok_status`, `script.ledblok_klok`,
`script.ledblok_dimmen` (5 %), `script.ledblok_fel` (60 %); kopie in `ha/script-ledblok.yaml` in de homelab-repo.
**Dashboard** "Thuis" → view **Systeem** → sectie "Ledblok (rack)".

**Google Assistant** (koppeling beschreven in de homelab-repo, `docs/GOOGLE-ASSISTANT.md`):
- "Hey Google, zet het ledblok uit / aan", "zet het ledblok op 30 procent" (ook: ledscherm, rackscherm, serverscherm);
- "Hey Google, activeer Ledblok klok / Ledblok status / Ledblok dimmen / Ledblok fel".
Eigen tekst kan niet via Google (Google kent geen tekstvelden); dat gaat via de app of een HA-automatisering.

Topics (zenohd-MQTT op de CoreMP135, 1-op-1 Zenoh): `ledblok/zet` (`{"state":"ON","brightness":30}`),
`ledblok/tekst` (platte tekst), `ledblok/modus` (`status`/`klok`); status op `ledblok/staat`.

**Opdrachtregel** op de CoreMP135 (stop eerst de dienst, het blok accepteert één verbinding):
```bash
systemctl stop ledblok
ledblok info                 # schermgrootte en ruwe info (zet ook de klok)
ledblok aan | uit
ledblok helderheid 20
ledblok draai 2              # 180°, als het blok ondersteboven hangt
ledblok klok 1               # ingebouwde klok, stijl 0–8
ledblok tekst "Hallo"        # lichtkrant
ledblok afbeelding plaatje.png   # of .gif (wordt niet geschaald: maak hem 32×32)
systemctl start ledblok
```

## Brug naar HA (ingesteld 2026-11-04)

De Mosquitto-brug in HA laat de ledblok-topics door (getest: helderheid en tekst vanuit HA komen aan). Kopie in `deploy/ha-mosquitto-bridge.conf` in de homelab-repo;
op HA in `/share/mosquitto/bridge-coremp135.conf` (back-up van daarvoor: `.vorig`), daarna Mosquitto-add-on herstart:
```
topic ledblok/staat in 0
topic homeassistant/+/ledblok/+/config in 0
topic ledblok/zet out 0
topic ledblok/tekst out 0
topic ledblok/modus out 0
```

## Protocol (voor wie verder wil)

Bron: reverse engineering door [pypixelcolor](https://github.com/lucagoc/pypixelcolor) (MIT); eigen implementatie in
[`src/protocol.rs`](../src/protocol.rs). GATT-dienst `0xFA`: schrijven op `fa02`, antwoorden op `fa03`.
- **Notificaties op `fa03` moeten aan staan**, anders verbreekt het blok na een paar seconden de verbinding.
- **Schrijven zonder antwoord** (`type=command`): met `request` geeft het blok ATT-fout `0x0e`.
- Commando's: aan/uit `05 00 07 01 <0/1>`, helderheid `05 00 04 80 <0–100>`, draaien `05 00 06 80 <0–3>`,
  info + tijd `08 00 01 80 <u> <m> <s> 00` (antwoord byte 4 = type, `0x81` = 32×32), klok `0b 00 06 01 <stijl> <24u> <datum> <jj mm dd wd>`.
- Afbeelding: het blok decodeert zelf **PNG** (`02 00`) of **GIF** (`03 00`, bewegend). Kop: lengte (2 B LE),
  type, `00`, venster (`00` eerste, `02` volgende), bestandsgrootte (4 B LE), CRC32 (4 B LE), `00`/`02`, opslagvak;
  per 12 KiB een venster, dat het blok bevestigt met `05 00 02 00 03`. Stukken van 244 bytes (MTU 517).

## Bouwen en uitrollen

```bash
source ~/.cargo/env; export PATH="$HOME/.local/zig/bin:$PATH" CARGO_ZIGBUILD_ZIG_PATH="$HOME/.local/zig/bin/zig"
cargo test -p ledblok                     # protocol + voorbeeldplaatjes in target/ledblok-*.png
cargo zigbuild --release -p ledblok --target armv7-unknown-linux-musleabihf
scp target/armv7-unknown-linux-musleabihf/release/ledblok root@10.10.30.144:/usr/local/bin/ledblok
ssh root@10.10.30.144 systemctl restart ledblok
```
Op het apparaat: `/etc/systemd/system/ledblok.service` (bron [`deploy/ledblok.service`](../deploy/ledblok.service)),
`/etc/default/ledblok` (bron [`deploy/ledblok.default`](../deploy/ledblok.default)), logs `journalctl -u ledblok -f`.
De status (`ledblok/staat`) gaat elke minuut opnieuw de deur uit; na een herstart geldt weer `LEDBLOK_HELDERHEID`.
Valt de verbinding weg (blok uit, buiten bereik), dan probeert de dienst het elke 30 s opnieuw.
