# ledblok

Rust-programma dat een goedkoop **BLE-pixeldisplay van 32×32** (iPixel Color, verkocht bij de Action als "ledblok")
aanstuurt vanaf een **M5Stack CoreMP135**. Het blok hangt in het serverrack en toont tijd, datum, de bereikbaarheid
van de servers en de UPS-status, met een lichtkrant bij gebeurtenissen: een server die wegvalt, de UPS op accu of een
P2000-melding in de eigen gemeente. Bediening via Home Assistant (MQTT-discovery) of de opdrachtregel.

Persoonlijk project, afgestemd op de eigen hardware; geen product en geen ondersteuning.

| Statusscherm | Lichtkrant (P2000-melding) |
|---|---|
| ![Statusscherm: tijd, datum, zes serverblokjes (één rood), UPS 100% en 42 W](docs/img/ledblok-status.png) | ![Lichtkrant met rode kop P1 en schuivende tekst](docs/img/ledblok-krant.png) |

*Voorbeeldbeelden uit de test `beeld::tests::voorbeelden`, 10× vergroot.*

## Functies

- **Statusscherm**: tijd, datum, tot zes serverblokjes (groen/rood/grijs, TCP-check elke 30 s), accu en vermogen van
  de UPS met accubalk (oranje = op accu);
- **lichtkrant** bij server weg, UPS op accu / stroom terug, P2000-melding (kleur per discipline) en eigen tekst;
- **Home Assistant** via MQTT-discovery: licht (aan/uit, helderheid), tekstveld, modus (`status`/`klok`),
  verbindingsstatus;
- **opdrachtregel**: `info`, `aan`/`uit`, `helderheid`, `draai`, `klok`, `tekst`, `afbeelding` (PNG/GIF);
- eigen implementatie van het BLE-protocol (GATT `0xFA`), BlueZ via pure-Rust D-Bus (`zbus`), statisch musl-binary;
- herverbindt zelf als het blok uit of buiten bereik is.

## Architectuur

```mermaid
flowchart LR
  subgraph core["M5Stack CoreMP135"]
    zenohd["zenohd<br/>(Zenoh-router + MQTT)"]
    led["ledblok dienst"]
    bluez["BlueZ (hci0)"]
  end
  p2000["p2000-web<br/>p2000/verrijkt"] -- Zenoh --> zenohd
  dec["p2000coremp135<br/>ups/*/status"] -- Zenoh --> zenohd
  zenohd -- "p2000/verrijkt, ups/*/status,<br/>ledblok/zet|tekst|modus" --> led
  led -- "ledblok/staat + HA-discovery" --> zenohd
  zenohd <-- "MQTT-brug" --> ha["Home Assistant"]
  servers["servers (TCP-check)"] -.-> led
  led -- "D-Bus" --> bluez -- "BLE GATT 0xFA" --> blok["iPixel 32×32"]
```

## Projectstructuur

| Pad | Inhoud |
|---|---|
| `src/main.rs` | opdrachtregel en de dienst (statusscherm, lichtkrant, Zenoh, HA-discovery, serverchecks) |
| `src/beeld.rs` | 32×32-beelden tekenen (embedded-graphics), lichtkrant-frames, PNG/GIF, voorbeeldtest |
| `src/protocol.rs` | iPixel-protocol: commando's en afbeeldingen in vensters |
| `src/ble.rs` | BLE-verbinding via BlueZ over D-Bus (`zbus`) |
| `deploy/` | systemd-unit en voorbeeldinstellingen (`/etc/default/ledblok`) |
| `scripts/build.sh` | cross-compile voor de CoreMP135 |
| `docs/LEDBLOK.md` | volledige beschrijving: schermen, bediening, topics, protocol, uitrollen |

Afhankelijkheid: `p2000-model` uit [p2000](https://github.com/phendriksnl/p2000) (via git) voor de P2000-meldingen.

## Bouwen, testen en uitrollen

```bash
cargo test                              # protocol + voorbeeldplaatjes ledblok-status.png / ledblok-krant.png
scripts/build.sh                        # -> target/armv7-unknown-linux-musleabihf/release/ledblok (cargo-zigbuild)
scp target/armv7-unknown-linux-musleabihf/release/ledblok root@<coremp135>:/usr/local/bin/ledblok
ssh root@<coremp135> systemctl restart ledblok
```

`scripts/build.sh` verwacht zig in `~/.local/zig` (of `CARGO_ZIGBUILD_ZIG_PATH`) en de rust-target
`armv7-unknown-linux-musleabihf`. Op het apparaat: unit [`deploy/ledblok.service`](deploy/ledblok.service),
instellingen [`deploy/ledblok.default`](deploy/ledblok.default) → `/etc/default/ledblok` (MAC van het blok,
servers, gemeenten, helderheid), logs met `journalctl -u ledblok -f`.

Het blok accepteert één BLE-verbinding: stop de dienst voordat je de opdrachtregel gebruikt.

```bash
systemctl stop ledblok
ledblok info                 # schermgrootte en ruwe info (zet ook de klok)
ledblok tekst "Hallo"        # lichtkrant
ledblok afbeelding plaatje.png
systemctl start ledblok
```

## Documentatie

- [docs/LEDBLOK.md](docs/LEDBLOK.md): schermen, bediening (HA, Google Assistant, MQTT-topics, opdrachtregel),
  MQTT-brug, protocol en uitrollen
- Gerelateerd: [p2000](https://github.com/phendriksnl/p2000) (decoder en webapp die de meldingen en UPS-status leveren)

## Licentie

MIT, zie [LICENSE](LICENSE). Het protocol is gebaseerd op het reverse-engineeringwerk van
[pypixelcolor](https://github.com/lucagoc/pypixelcolor) (MIT).
