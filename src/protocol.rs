//! Protocol van de iPixel Color-pixeldisplays (BLE-naam `LED_BLE_…`, o.a. verkocht bij de Action).
//! Dienst `0xFA`: schrijven op `fa02`, antwoorden/bevestigingen via notificaties op `fa03`.
//! Bron: reverse engineering door het project pypixelcolor (github.com/lucagoc/pypixelcolor, MIT).
//!
//! Elk commando begint met de lengte (2 bytes little-endian) en dan commando-id + type.

pub const WRITE_UUID: &str = "0000fa02-0000-1000-8000-00805f9b34fb";
pub const NOTIFY_UUID: &str = "0000fa03-0000-1000-8000-00805f9b34fb";

/// Grootte van een venster bij het versturen van een bestand; na elk venster komt een bevestiging.
pub const VENSTER: usize = 12 * 1024;

pub fn aan(aan: bool) -> Vec<u8> {
    vec![5, 0, 7, 1, aan as u8]
}

/// Helderheid 0–100.
pub fn helderheid(procent: u8) -> Vec<u8> {
    vec![5, 0, 4, 0x80, procent.min(100)]
}

/// Apparaatinfo opvragen; zet meteen de tijd (uur, minuut, seconde).
pub fn info(uur: u8, min: u8, sec: u8) -> Vec<u8> {
    vec![8, 0, 1, 0x80, uur, min, sec, 0]
}

/// Ingebouwde klok. Stijl 0–8; datum als (jaar % 100, maand, dag, weekdag 1 = maandag).
pub fn klok(stijl: u8, h24: bool, datum_tonen: bool, datum: (u8, u8, u8, u8)) -> Vec<u8> {
    vec![11, 0, 6, 1, stijl.min(8), h24 as u8, datum_tonen as u8, datum.0, datum.1, datum.2, datum.3]
}

/// Draaien van het beeld: 0 = normaal, 1 = 90°, 2 = 180°, 3 = 270°.
pub fn orientatie(stand: u8) -> Vec<u8> {
    vec![5, 0, 6, 0x80, stand.min(3)]
}

/// Een PNG (stilstaand) of GIF (bewegend) versturen, in vensters van 12 KiB.
/// `vak` 0 = alleen tonen, 1.. = ook opslaan in dat geheugenvak.
pub fn bestand(data: &[u8], gif: bool, vak: u8) -> Vec<Vec<u8>> {
    let lengte = (data.len() as u32).to_le_bytes();
    let crc = crc32fast::hash(data).to_le_bytes();
    data.chunks(VENSTER)
        .enumerate()
        .map(|(i, stuk)| {
            let mut f = vec![if gif { 3 } else { 2 }, 0, if i == 0 { 0 } else { 2 }];
            f.extend_from_slice(&lengte);
            f.extend_from_slice(&crc);
            f.extend_from_slice(&[if gif { 2 } else { 0 }, vak]);
            f.extend_from_slice(stuk);
            let mut m = ((f.len() + 2) as u16).to_le_bytes().to_vec();
            m.extend(f);
            m
        })
        .collect()
}

/// Is deze notificatie een bevestiging van een venster (`05 .. .. .. 00/01/03`)?
pub fn is_bevestiging(n: &[u8]) -> bool {
    n.len() >= 5 && n[0] == 5 && matches!(n[4], 0 | 1 | 3)
}

/// Schermgrootte uit het antwoord op [`info`] (byte 4 = apparaattype).
pub fn schermgrootte(antwoord: &[u8]) -> Option<(u32, u32)> {
    let t = *antwoord.get(4)?;
    Some(match t {
        128 => (64, 64),
        129 => (32, 32),
        130 => (32, 16),
        131 => (64, 16),
        132 => (96, 16),
        133 => (64, 20),
        134 => (128, 32),
        135 => (144, 16),
        136 => (192, 16),
        137 => (48, 24),
        138 => (64, 32),
        139 | 141 => (96, 32),
        140 => (128, 32),
        142 => (160, 32),
        143 => (192, 32),
        144 => (256, 32),
        145 => (320, 32),
        146 => (384, 32),
        147 => (448, 32),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opbouw() {
        assert_eq!(aan(false), [5, 0, 7, 1, 0]);
        assert_eq!(helderheid(150), [5, 0, 4, 0x80, 100]);
        let v = bestand(&[1, 2, 3], false, 0);
        assert_eq!(v.len(), 1);
        // lengte = 2 + 3 + 4 + 4 + 2 + 3 = 18
        assert_eq!(&v[0][..5], &[18, 0, 2, 0, 0]);
        assert_eq!(&v[0][5..9], &3u32.to_le_bytes());
        assert_eq!(bestand(&vec![0; VENSTER + 1], true, 0).len(), 2);
        assert_eq!(bestand(&vec![0; VENSTER + 1], true, 0)[1][4], 2);
        assert_eq!(schermgrootte(&[0, 0, 0, 0, 129]), Some((32, 32)));
        assert!(is_bevestiging(&[5, 0, 2, 0, 1]));
    }
}
