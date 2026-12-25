# CLAUDE.md / AGENTS.md: ledblok

Instructies voor AI-agents en mensen die hier werken. `AGENTS.md` is een symlink naar dit bestand.

## In één alinea

Eén Rust-binary die een goedkoop BLE-pixeldisplay van 32×32 (iPixel Color) aanstuurt vanaf een M5Stack CoreMP135.
De subopdracht `ledblok dienst` toont tijd, datum, serverblokjes (TCP-check elke 30 s) en de UPS-status, met een
lichtkrant bij gebeurtenissen (server weg, UPS op accu, P2000-melding in een ingestelde gemeente, eigen tekst).
Invoer via Zenoh (`p2000/verrijkt`, `ups/*/status`, `ledblok/zet|tekst|modus`), bediening via Home Assistant
(MQTT-discovery via de Zenoh-MQTT-brug) of de opdrachtregel. BLE via BlueZ over pure-Rust D-Bus (`zbus`), statisch
musl. Volledige beschrijving: `docs/LEDBLOK.md`.

## Taal en stijl

- Docs, commentaar, logregels, CLI-teksten en commitberichten in het **Nederlands**; subopdrachten ook (`aan`, `uit`,
  `helderheid`, `draai`, `klok`, `tekst`, `afbeelding`, `dienst`). Volg de stijl van het bestand.
- Rust edition 2021, één crate zonder workspace. Geen `rust-toolchain.toml`: rustup met target
  `armv7-unknown-linux-musleabihf`. `cargo fmt`.
- Afhankelijkheden licht en musl-vriendelijk houden (geen libdbus, geen TLS-stack: Zenoh alleen tcp/udp).

## Harde regels

1. **Deze repo is publiek.** Geen interne IP-adressen, hostnamen van privé-infrastructuur, containernummers,
   persoonsnamen, e-mailadressen, thuispaden of geheimen in code, defaults, docs of commitberichten. Gebruik
   placeholders (`<coremp135>`) of RFC 5737-adressen (`192.0.2.0/24`) in voorbeelden.
2. `p2000-model` komt via git uit de p2000-repo (`Cargo.toml`); de versie staat vast in `Cargo.lock`. Bijwerken
   met `cargo update -p p2000-model`, bewust en apart gecommit.
3. Het blok accepteert één BLE-verbinding: de dienst moet stoppen voordat de opdrachtregel verbindt. Houd het
   herverbinden robuust (blok uit of buiten bereik mag de dienst niet laten crashen).
4. Protocolwijzigingen in `src/protocol.rs` alleen op basis van gecontroleerd gedrag of de referentie
   (pypixelcolor); onzekere aannames als zodanig markeren.
5. Niet uitrollen naar het apparaat zonder expliciete opdracht.

## Kaart

| Pad | Wat |
|---|---|
| `src/main.rs` | CLI (clap) en de dienst: statusscherm, lichtkrant, Zenoh, HA-discovery, serverchecks; instellingen via `LEDBLOK_*`-omgevingsvariabelen |
| `src/beeld.rs` | 32×32-beelden (embedded-graphics), lichtkrant-frames, PNG/GIF, test `beeld::tests::voorbeelden` |
| `src/protocol.rs` | iPixel-protocol: commando's, afbeeldingen in vensters (CRC32) |
| `src/ble.rs` | BLE-verbinding via BlueZ over D-Bus (`zbus`), GATT-service `0xFA` |
| `deploy/ledblok.service` | systemd-unit (`ledblok dienst`, `EnvironmentFile=/etc/default/ledblok`) |
| `deploy/ledblok.default` | voorbeeldinstellingen: MAC van het blok, servers, gemeenten, helderheid |
| `scripts/build.sh` | cross-compile armv7-musl met cargo-zigbuild |
| `.cargo/config.toml` | `target-cpu=cortex-a7` voor de armv7-target |
| `docs/LEDBLOK.md` | schermen, bediening (HA, MQTT-topics, CLI), MQTT-brug, protocol, uitrollen; `docs/img/` voorbeeldbeelden |

## Bouwen, testen, uitrollen

```sh
cargo test                  # protocoltests + voorbeeldplaatjes ledblok-status.png / ledblok-krant.png
scripts/build.sh            # -> target/armv7-unknown-linux-musleabihf/release/ledblok
```

`scripts/build.sh` verwacht zig in `~/.local/zig` (of `CARGO_ZIGBUILD_ZIG_PATH`). Uitrollen (alleen op verzoek):
binary naar `/usr/local/bin/ledblok` op `<coremp135>` kopiëren en `systemctl restart ledblok`; logs met
`journalctl -u ledblok -f`.

## Controleren voor je klaar bent

```sh
cargo test
cargo clippy --all-targets
```

- Beeld gewijzigd? Bekijk de door de test gemaakte voorbeeldplaatjes en werk `docs/img/` alleen bij als dat de
  bedoeling is.
- `git diff` nalopen op adressen, hostnamen en geheimen (regel 1).
- Geen zware builds naast elkaar draaien.
