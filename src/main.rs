//! `ledblok`: het BLE-pixeldisplay (Action, iPixel Color, 32×32) in het rack aansturen vanaf de CoreMP135.
//!
//! `ledblok dienst` toont een statusscherm (tijd, datum, servers, UPS) en een lichtkrant bij gebeurtenissen
//! (server weg, UPS op accu, P2000-melding in de eigen gemeente). Bediening vanuit Home Assistant via Zenoh/MQTT
//! (`ledblok/zet`, `ledblok/tekst`, `ledblok/modus`; status op `ledblok/staat`). Zie docs/LEDBLOK.md.

mod beeld;
mod ble;
mod protocol;

use std::collections::VecDeque;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use beeld::{Beeld, Ups};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// MAC-adres van het blok (BLE-naam LED_BLE_…). Zonder: `LEDBLOK_MAC` uit /etc/default/ledblok.
    #[arg(long, env = "LEDBLOK_MAC")]
    mac: Option<String>,
    #[arg(long, env = "LEDBLOK_ADAPTER", default_value = "hci0")]
    adapter: String,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Verbinden en apparaatinfo tonen (zet ook de tijd).
    Info,
    /// Scherm aan.
    Aan,
    /// Scherm uit.
    Uit,
    /// Helderheid 0–100.
    Helderheid { procent: u8 },
    /// Ingebouwde klok (stijl 0–8).
    Klok {
        #[arg(default_value_t = 1)]
        stijl: u8,
    },
    /// PNG of GIF tonen.
    Afbeelding { pad: std::path::PathBuf },
    /// Beeld draaien: 0 = normaal, 1 = 90°, 2 = 180°, 3 = 270° (blijft bewaard in het blok).
    Draai { stand: u8 },
    /// Lichtkrant met eigen tekst.
    Tekst { tekst: String },
    /// Doorlopend: statusscherm, meldingen en bediening via Zenoh/MQTT.
    Dienst(Dienst),
}

#[derive(clap::Args, Clone)]
struct Dienst {
    /// Servers als naam=host:poort (TCP-check), komma-gescheiden; volgorde = blokjes van links naar rechts.
    #[arg(
        long,
        env = "LEDBLOK_SERVERS",
        value_delimiter = ',',
    )]
    servers: Vec<String>,
    /// P2000-meldingen uit deze gemeenten tonen (komma-gescheiden, zoals PDOK ze noemt).
    #[arg(long, env = "LEDBLOK_GEMEENTEN", value_delimiter = ',')]
    gemeenten: Vec<String>,
    /// Helderheid bij de start (0–100); later via HA.
    #[arg(long, env = "LEDBLOK_HELDERHEID", default_value_t = 20)]
    helderheid: u8,
    /// Zenoh-router (client-modus).
    #[arg(long, env = "LEDBLOK_CONNECT", default_value = "tcp/127.0.0.1:7447")]
    connect: String,
    #[arg(long, env = "LEDBLOK_HA_PREFIX", default_value = "homeassistant")]
    ha_prefix: String,
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let a = Args::parse();
    let mac = match a.mac {
        Some(m) => m,
        None => mac_uit_default().ok_or_else(|| anyhow::anyhow!("geen MAC: geef --mac of zet LEDBLOK_MAC (ook in /etc/default/ledblok)"))?,
    };
    if let Cmd::Dienst(d) = a.cmd {
        return dienst(&a.adapter, &mac, d).await;
    }
    let mut blok = ble::Blok::verbind(&a.adapter, &mac).await?;
    match a.cmd {
        Cmd::Info => println!("{}×{} pixels, info: {}", blok.grootte.0, blok.grootte.1, ble::hex(&blok.info)),
        Cmd::Aan => blok.stuur(&protocol::aan(true)).await?,
        Cmd::Uit => blok.stuur(&protocol::aan(false)).await?,
        Cmd::Helderheid { procent } => blok.stuur(&protocol::helderheid(procent)).await?,
        Cmd::Draai { stand } => blok.stuur(&protocol::orientatie(stand)).await?,
        Cmd::Klok { stijl } => blok.stuur(&klok(stijl)).await?,
        Cmd::Afbeelding { pad } => {
            let data = std::fs::read(&pad)?;
            let gif = pad.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
            blok.bestand(&data, gif, 0).await?
        }
        Cmd::Tekst { tekst } => {
            let (b, h) = blok.grootte;
            blok.bestand(&beeld::gif(&beeld::lichtkrant(b, h, "", beeld::BLAUW, &tekst, beeld::WIT, 1), 4), true, 0).await?
        }
        Cmd::Dienst(_) => unreachable!(),
    }
    blok.verbreek().await;
    Ok(())
}

/// `LEDBLOK_MAC` uit /etc/default/ledblok, zodat de opdrachtregel op het apparaat zonder --mac werkt.
fn mac_uit_default() -> Option<String> {
    let tekst = std::fs::read_to_string("/etc/default/ledblok").ok()?;
    tekst.lines().find_map(|l| {
        let w = l.trim().strip_prefix("LEDBLOK_MAC=")?.trim().trim_matches(|c| c == '"' || c == '\'');
        (!w.is_empty()).then(|| w.to_string())
    })
}

fn klok(stijl: u8) -> Vec<u8> {
    use chrono::Datelike;
    let d = chrono::Local::now();
    protocol::klok(stijl, true, true, ((d.year() % 100) as u8, d.month() as u8, d.day() as u8, d.weekday().number_from_monday() as u8))
}

enum Gebeurtenis {
    Servers(Vec<Option<bool>>),
    Ups(Value),
    P2000(Value),
    Zet(Value),
    Tekst(String),
    Modus(String),
    HaOnline,
}

/// Wat er nu op het scherm hoort.
#[derive(Clone, PartialEq)]
enum Inhoud {
    Status(Beeld),
    Klok,
    Krant(u64),
}

struct Krant {
    id: u64,
    gif: Vec<u8>,
    duur: Duration,
}

async fn dienst(adapter: &str, mac: &str, d: Dienst) -> Result<()> {
    let servers: Vec<(String, String)> =
        d.servers.iter().filter_map(|s| s.split_once('=').map(|(n, a)| (n.trim().to_string(), a.trim().to_string()))).collect();
    let (tx, mut rx) = mpsc::channel::<Gebeurtenis>(64);

    // Servers elke 30 s controleren (TCP-verbinding binnen 3 s)
    {
        let (tx, adressen): (_, Vec<String>) = (tx.clone(), servers.iter().map(|s| s.1.clone()).collect());
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_secs(30));
            loop {
                t.tick().await;
                let mut uit = Vec::new();
                for a in &adressen {
                    let ok = tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(a.as_str())).await;
                    uit.push(Some(matches!(ok, Ok(Ok(_)))));
                }
                if tx.send(Gebeurtenis::Servers(uit)).await.is_err() {
                    break;
                }
            }
        });
    }

    // Zenoh: UPS, P2000 (verrijkt) en bediening vanuit HA
    let mut cfg = zenoh::Config::default();
    cfg.insert_json5("mode", "\"client\"").map_err(|e| anyhow::anyhow!("{e}"))?;
    cfg.insert_json5("connect/endpoints", &serde_json::to_string(&[&d.connect])?).map_err(|e| anyhow::anyhow!("{e}"))?;
    let z = zenoh::open(cfg).await.map_err(|e| anyhow::anyhow!("zenoh: {e}"))?;
    let ha_status = format!("{}/status", d.ha_prefix);
    for (sleutel, soort) in [("ups/*/status", 0), ("p2000/verrijkt", 1), ("ledblok/zet", 2), ("ledblok/tekst", 3), ("ledblok/modus", 4), (ha_status.as_str(), 5)] {
        let sub = z.declare_subscriber(sleutel).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Ok(s) = sub.recv_async().await {
                let t = s.payload().try_to_string().map(|c| c.to_string()).unwrap_or_default();
                let j = || serde_json::from_str::<Value>(&t).unwrap_or(Value::Null);
                let g = match soort {
                    0 => Gebeurtenis::Ups(j()),
                    1 => Gebeurtenis::P2000(j()),
                    2 => Gebeurtenis::Zet(j()),
                    3 => Gebeurtenis::Tekst(t),
                    4 => Gebeurtenis::Modus(t.trim().to_string()),
                    _ if t.trim() == "online" => Gebeurtenis::HaOnline,
                    _ => continue,
                };
                if tx.send(g).await.is_err() {
                    break;
                }
            }
        });
    }

    let mut blok: Option<ble::Blok> = None;
    let mut volgende_poging = Instant::now();
    let mut getoond: Option<Inhoud> = None;
    let mut aan = true;
    let mut helderheid = d.helderheid;
    let mut modus = "status".to_string();
    let mut toestand: Vec<Option<bool>> = vec![None; servers.len()];
    let mut ups: Option<Ups> = None;
    let mut kranten: VecDeque<Krant> = VecDeque::new();
    let mut huidige: Option<(Krant, Instant)> = None;
    let mut teller = 0u64;
    let mut staat_gewijzigd = true;
    let mut discovery = tokio::time::interval(Duration::from_secs(300));
    let mut tik = tokio::time::interval(Duration::from_secs(1));
    let mut controle = tokio::time::interval(Duration::from_secs(60));
    let (b, h) = (32, 32);

    let mut krant = |kranten: &mut VecDeque<Krant>, kop: &str, kopkleur, tekst: &str, kleur, duur: u64| {
        teller += 1;
        let beelden = beeld::lichtkrant(b, h, kop, kopkleur, tekst, kleur, 1);
        tracing::info!("lichtkrant: {kop} {tekst}");
        kranten.push_back(Krant { id: teller, gif: beeld::gif(&beelden, 4), duur: Duration::from_secs(duur) });
        while kranten.len() > 5 {
            kranten.pop_front();
        }
    };

    loop {
        tokio::select! {
            _ = tik.tick() => {}
            _ = controle.tick() => {
                // Status elke minuut opnieuw (zenohd bewaart niets; HA kan net later gaan luisteren)
                staat_gewijzigd = true;
                if let Some(bl) = &blok {
                    if !bl.verbonden().await {
                        tracing::warn!("verbinding met het blok verbroken");
                        blok = None;
                        staat_gewijzigd = true;
                    }
                }
            }
            _ = discovery.tick() => { publiceer_discovery(&z, &d.ha_prefix).await; staat_gewijzigd = true; }
            Some(g) = rx.recv() => match g {
                Gebeurtenis::Servers(v) => {
                    for (i, (oud, nieuw)) in toestand.iter().zip(&v).enumerate() {
                        if *oud == Some(true) && *nieuw == Some(false) {
                            krant(&mut kranten, "!!", beeld::ROOD, &format!("{} onbereikbaar", servers[i].0), beeld::WIT, 60);
                        }
                    }
                    toestand = v;
                }
                Gebeurtenis::Ups(j) => {
                    let u = Ups {
                        accu: j["battery_charge"].as_f64(),
                        watt: j["power_w"].as_f64(),
                        op_accu: j["on_battery"].as_bool().unwrap_or(false),
                    };
                    let was = ups.as_ref().map(|u| u.op_accu);
                    if was == Some(false) && u.op_accu {
                        krant(&mut kranten, "UPS", beeld::ORANJE, &format!("stroom weg! accu {:.0}%", u.accu.unwrap_or(0.0)), beeld::ORANJE, 120);
                    } else if was == Some(true) && !u.op_accu {
                        krant(&mut kranten, "UPS", beeld::GROEN, "stroom terug", beeld::GROEN, 20);
                    }
                    ups = Some(u);
                }
                Gebeurtenis::P2000(j) => {
                    let gemeente = j["gemeente"].as_str().unwrap_or("");
                    if d.gemeenten.iter().any(|g| g.eq_ignore_ascii_case(gemeente)) {
                        let disc = j["discipline"].as_str().unwrap_or("");
                        let kop = match disc { "brandweer" => "BRW", "ambulance" => "AMBU", "politie" => "POL", "knrm" => "KNRM", _ => "P2000" };
                        let soort = j["incident"].as_str().map(p2000_model::incident::soort_naam).filter(|s| !s.is_empty());
                        let plek = j["plek"].as_str().unwrap_or(gemeente);
                        let tekst = match soort {
                            Some(s) => format!("{s} - {plek}"),
                            None => format!("{} - {plek}", j["tekst"].as_str().unwrap_or("")),
                        };
                        let prio = if j["prio"] == "high" { 180 } else { 90 };
                        krant(&mut kranten, kop, beeld::discipline_kleur(disc), &tekst, beeld::WIT, prio);
                    }
                }
                Gebeurtenis::Zet(j) => {
                    if let Some(s) = j["state"].as_str() { aan = s.eq_ignore_ascii_case("on"); }
                    if let Some(h) = j["brightness"].as_u64() { helderheid = h.min(100) as u8; aan = true; }
                    if let Some(bl) = &mut blok {
                        let _ = bl.stuur(&protocol::helderheid(helderheid)).await;
                        let _ = bl.stuur(&protocol::aan(aan)).await;
                    }
                    staat_gewijzigd = true;
                }
                Gebeurtenis::Tekst(t) if !t.trim().is_empty() => {
                    krant(&mut kranten, "", beeld::BLAUW, t.trim(), beeld::WIT, 120);
                }
                Gebeurtenis::Tekst(_) => {}
                Gebeurtenis::Modus(m) => {
                    if m == "status" || m == "klok" { modus = m; staat_gewijzigd = true; }
                }
                Gebeurtenis::HaOnline => { publiceer_discovery(&z, &d.ha_prefix).await; staat_gewijzigd = true; }
            }
        }

        // Verbinding (opnieuw) maken, hooguit elke 30 s een poging
        if blok.is_none() && Instant::now() >= volgende_poging {
            volgende_poging = Instant::now() + Duration::from_secs(30);
            match ble::Blok::verbind(adapter, mac).await {
                Ok(mut bl) => {
                    let _ = bl.stuur(&protocol::helderheid(helderheid)).await;
                    let _ = bl.stuur(&protocol::aan(aan)).await;
                    blok = Some(bl);
                    getoond = None;
                    staat_gewijzigd = true;
                }
                Err(e) => tracing::warn!("blok niet bereikbaar: {e:#}"),
            }
        }

        // Lichtkrant afgelopen? Dan de volgende uit de rij
        if huidige.as_ref().is_some_and(|(_, tot)| Instant::now() >= *tot) {
            huidige = None;
        }
        if huidige.is_none() {
            huidige = kranten.pop_front().map(|k| {
                let tot = Instant::now() + k.duur;
                (k, tot)
            });
        }

        let nu = chrono::Local::now().naive_local();
        let gewenst = match &huidige {
            Some((k, _)) => Inhoud::Krant(k.id),
            None if modus == "klok" => Inhoud::Klok,
            None => {
                let lijst: Vec<(String, Option<bool>)> = servers.iter().map(|s| s.0.clone()).zip(toestand.iter().copied()).collect();
                Inhoud::Status(beeld::status(nu, &lijst, ups.as_ref(), true))
            }
        };
        if let Some(bl) = &mut blok {
            if getoond.as_ref() != Some(&gewenst) {
                let r = match &gewenst {
                    Inhoud::Status(s) => bl.bestand(&s.png(), false, 0).await,
                    Inhoud::Klok => bl.stuur(&klok(1)).await,
                    Inhoud::Krant(_) => match &huidige {
                        Some((k, _)) => bl.bestand(&k.gif, true, 0).await,
                        None => Ok(()),
                    },
                };
                match r {
                    Ok(()) => getoond = Some(gewenst.clone()),
                    Err(e) => {
                        tracing::warn!("versturen mislukt, opnieuw verbinden: {e:#}");
                        bl.verbreek().await;
                        blok = None;
                        staat_gewijzigd = true;
                    }
                }
            }
        }
        if staat_gewijzigd {
            staat_gewijzigd = false;
            let s = json!({ "state": if aan { "ON" } else { "OFF" }, "brightness": helderheid, "modus": modus, "verbonden": blok.is_some() });
            let _ = z.put("ledblok/staat", s.to_string()).await;
        }
    }
}

/// HA MQTT-discovery (zenohd bewaart geen retained berichten: bij HA-birth en elke 5 min opnieuw).
async fn publiceer_discovery(z: &zenoh::Session, prefix: &str) {
    let apparaat = json!({ "identifiers": ["ledblok"], "name": "Ledblok rack", "manufacturer": "iPixel Color (Action)",
        "model": "LED_BLE 32×32", "via_device": "p2000_core", "sw_version": env!("CARGO_PKG_VERSION") });
    let beschikbaar = json!([{ "topic": "ledblok/staat", "value_template": "{{ 'online' if value_json.verbonden else 'offline' }}" }]);
    let configs = [
        ("light/ledblok/scherm", json!({ "name": "Scherm", "unique_id": "ledblok_scherm", "schema": "json",
            "command_topic": "ledblok/zet", "state_topic": "ledblok/staat", "brightness": true, "brightness_scale": 100,
            "icon": "mdi:led-matrix", "availability": beschikbaar, "device": apparaat })),
        ("text/ledblok/tekst", json!({ "name": "Tekst", "unique_id": "ledblok_tekst", "command_topic": "ledblok/tekst",
            "max": 100, "icon": "mdi:message-text", "device": apparaat })),
        ("select/ledblok/modus", json!({ "name": "Modus", "unique_id": "ledblok_modus", "command_topic": "ledblok/modus",
            "state_topic": "ledblok/staat", "value_template": "{{ value_json.modus }}", "options": ["status", "klok"],
            "icon": "mdi:view-dashboard", "device": apparaat })),
        ("binary_sensor/ledblok/verbonden", json!({ "name": "Verbonden", "unique_id": "ledblok_verbonden",
            "state_topic": "ledblok/staat", "value_template": "{{ 'ON' if value_json.verbonden else 'OFF' }}",
            "device_class": "connectivity", "entity_category": "diagnostic", "device": apparaat })),
    ];
    for (pad, c) in configs {
        let _ = z.put(format!("{prefix}/{pad}/config"), c.to_string()).await;
    }
    // HA even de tijd geven om zich op de nieuwe entiteiten te abonneren; daarna volgt de status
    tokio::time::sleep(Duration::from_secs(2)).await;
}
