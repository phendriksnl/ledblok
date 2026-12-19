//! Verbinding met het blok via BlueZ (D-Bus, zbus). Houdt de notificaties op `fa03` open: zonder die verbreekt
//! het blok na een paar seconden de verbinding.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout, Instant};
use zbus::fdo::{ObjectManagerProxy, PropertiesProxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, Proxy};

use crate::protocol;

pub struct Blok {
    apparaat: Proxy<'static>,
    schrijf: Proxy<'static>,
    notificaties: mpsc::Receiver<Vec<u8>>,
    stuk: usize,
    /// Breedte × hoogte in pixels (uit de apparaatinfo).
    pub grootte: (u32, u32),
    pub info: Vec<u8>,
}

async fn proxy(conn: &Connection, pad: &str, iface: &'static str) -> Result<Proxy<'static>> {
    Ok(zbus::proxy::Builder::new(conn)
        .destination("org.bluez")?
        .path(pad.to_string())?
        .interface(iface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?)
}

/// Objectpad van het eerste object onder `onder` met deze interface en (optioneel) UUID.
async fn zoek(om: &ObjectManagerProxy<'_>, onder: &str, iface: &str, uuid: Option<&str>) -> Result<Option<OwnedObjectPath>> {
    for (pad, ifaces) in om.get_managed_objects().await? {
        if !pad.as_str().starts_with(onder) {
            continue;
        }
        if let Some(props) = ifaces.iter().find(|(n, _)| n.as_str() == iface).map(|(_, p)| p) {
            let klopt = match uuid {
                None => true,
                Some(u) => props.get("UUID").and_then(|v| <&str>::try_from(&**v).ok()).is_some_and(|x| x.eq_ignore_ascii_case(u)),
            };
            if klopt {
                return Ok(Some(pad));
            }
        }
    }
    Ok(None)
}

impl Blok {
    /// Verbinden met het blok met dit MAC-adres (zoekt eerst als BlueZ het nog niet kent).
    pub async fn verbind(adapter: &str, mac: &str) -> Result<Self> {
        let conn = Connection::system().await.context("D-Bus (systeembus)")?;
        let om = ObjectManagerProxy::builder(&conn).destination("org.bluez")?.path("/")?.build().await?;
        let ad_pad = format!("/org/bluez/{adapter}");
        let dev_pad = format!("{ad_pad}/dev_{}", mac.to_uppercase().replace(':', "_"));

        if zoek(&om, &dev_pad, "org.bluez.Device1", None).await?.is_none() {
            tracing::info!("{mac} onbekend bij BlueZ, even zoeken");
            let ad = proxy(&conn, &ad_pad, "org.bluez.Adapter1").await?;
            let mut filter: HashMap<&str, Value> = HashMap::new();
            filter.insert("Transport", Value::from("le"));
            let _ = ad.call_method("SetDiscoveryFilter", &(filter,)).await;
            let _ = ad.call_method("StartDiscovery", &()).await;
            let eind = Instant::now() + Duration::from_secs(20);
            while Instant::now() < eind && zoek(&om, &dev_pad, "org.bluez.Device1", None).await?.is_none() {
                sleep(Duration::from_millis(500)).await;
            }
            let _ = ad.call_method("StopDiscovery", &()).await;
        }
        let apparaat = proxy(&conn, &dev_pad, "org.bluez.Device1").await?;
        if !apparaat.get_property::<bool>("Connected").await.unwrap_or(false) {
            apparaat.call_method("Connect", &()).await.with_context(|| format!("verbinden met {mac}"))?;
        }
        let eind = Instant::now() + Duration::from_secs(15);
        while !apparaat.get_property::<bool>("ServicesResolved").await.unwrap_or(false) {
            if Instant::now() > eind {
                bail!("diensten van {mac} niet gevonden");
            }
            sleep(Duration::from_millis(200)).await;
        }
        let w = zoek(&om, &dev_pad, "org.bluez.GattCharacteristic1", Some(protocol::WRITE_UUID)).await?.ok_or_else(|| anyhow!("geen fa02"))?;
        let n = zoek(&om, &dev_pad, "org.bluez.GattCharacteristic1", Some(protocol::NOTIFY_UUID)).await?.ok_or_else(|| anyhow!("geen fa03"))?;
        let schrijf = proxy(&conn, w.as_str(), "org.bluez.GattCharacteristic1").await?;
        let mtu = schrijf.get_property::<u16>("MTU").await.unwrap_or(23) as usize;
        let stuk = std::env::var("LEDBLOK_STUK").ok().and_then(|s| s.parse().ok()).unwrap_or(mtu.saturating_sub(3).clamp(20, 244));

        // Notificaties: eerst luisteren, dan aanzetten
        let props = PropertiesProxy::builder(&conn).destination("org.bluez")?.path(n.as_str().to_string())?.build().await?;
        let mut stroom = props.receive_properties_changed().await?;
        let (tx, notificaties) = mpsc::channel(64);
        tokio::spawn(async move {
            while let Some(sig) = stroom.next().await {
                let Ok(a) = sig.args() else { continue };
                if let Some(v) = a.changed_properties.get("Value") {
                    if let Ok(b) = v.try_clone().and_then(Vec::<u8>::try_from) {
                        tracing::debug!("← {}", hex(&b));
                        if tx.send(b).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
        proxy(&conn, n.as_str(), "org.bluez.GattCharacteristic1").await?.call_method("StartNotify", &()).await?;

        let mut blok = Blok { apparaat, schrijf, notificaties, stuk, grootte: (32, 32), info: Vec::new() };
        let nu = chrono::Local::now();
        use chrono::Timelike;
        let info = blok.vraag(&protocol::info(nu.hour() as u8, nu.minute() as u8, nu.second() as u8)).await?;
        blok.grootte = protocol::schermgrootte(&info).unwrap_or((32, 32));
        blok.info = info;
        tracing::info!("verbonden met {mac}: {}×{}, MTU {mtu}", blok.grootte.0, blok.grootte.1);
        Ok(blok)
    }

    pub async fn verbonden(&self) -> bool {
        self.apparaat.get_property::<bool>("Connected").await.unwrap_or(false)
    }

    pub async fn verbreek(&self) {
        let _ = self.apparaat.call_method("Disconnect", &()).await;
    }

    async fn schrijf(&self, data: &[u8]) -> Result<()> {
        tracing::debug!("→ {}", hex(&data[..data.len().min(32)]));
        // Schrijven zonder antwoord ("command"): met "request" geeft het blok ATT-fout 0x0e. Het blok bevestigt per
        // venster van 12 KiB zelf via een notificatie (zie `wacht_bevestiging`).
        for s in data.chunks(self.stuk) {
            let mut opt: HashMap<&str, Value> = HashMap::new();
            opt.insert("type", Value::from(std::env::var("LEDBLOK_SCHRIJF").unwrap_or_else(|_| "command".into())));
            self.schrijf.call_method("WriteValue", &(s, opt)).await.context("schrijven naar fa02")?;
        }
        Ok(())
    }

    fn leeg(&mut self) {
        while self.notificaties.try_recv().is_ok() {}
    }

    /// Commando sturen en op de bevestiging wachten (max. 8 s).
    pub async fn stuur(&mut self, cmd: &[u8]) -> Result<()> {
        self.leeg();
        self.schrijf(cmd).await?;
        self.wacht_bevestiging().await
    }

    async fn wacht_bevestiging(&mut self) -> Result<()> {
        let eind = Instant::now() + Duration::from_secs(8);
        loop {
            let n = timeout(eind.saturating_duration_since(Instant::now()), self.notificaties.recv())
                .await
                .map_err(|_| anyhow!("geen bevestiging van het blok"))?
                .ok_or_else(|| anyhow!("notificaties gestopt"))?;
            if protocol::is_bevestiging(&n) {
                return Ok(());
            }
        }
    }

    /// Commando sturen en het eerste antwoord teruggeven.
    pub async fn vraag(&mut self, cmd: &[u8]) -> Result<Vec<u8>> {
        self.leeg();
        self.schrijf(cmd).await?;
        timeout(Duration::from_secs(8), self.notificaties.recv())
            .await
            .map_err(|_| anyhow!("geen antwoord van het blok"))?
            .ok_or_else(|| anyhow!("notificaties gestopt"))
    }

    /// PNG of GIF tonen (en optioneel opslaan in vak 1..).
    pub async fn bestand(&mut self, data: &[u8], gif: bool, vak: u8) -> Result<()> {
        for venster in protocol::bestand(data, gif, vak) {
            self.stuur(&venster).await?;
        }
        Ok(())
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}
