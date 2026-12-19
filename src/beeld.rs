//! Tekenen op het (kleine) scherm met embedded-graphics, en coderen als PNG (stilstaand) of GIF (lichtkrant).

use embedded_graphics::mono_font::iso_8859_1::{FONT_4X6, FONT_6X10};
use embedded_graphics::mono_font::{MonoFont, MonoTextStyle};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::{Baseline, Text};

#[derive(Clone, PartialEq)]
pub struct Beeld {
    pub b: u32,
    pub h: u32,
    px: Vec<[u8; 3]>,
}

impl Beeld {
    pub fn nieuw(b: u32, h: u32) -> Self {
        Beeld { b, h, px: vec![[0; 3]; (b * h) as usize] }
    }

    pub fn png(&self) -> Vec<u8> {
        let mut uit = Vec::new();
        let mut e = png::Encoder::new(&mut uit, self.b, self.h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().expect("png-kop");
        w.write_image_data(&self.px.concat()).expect("png-data");
        drop(w);
        uit
    }

    /// Vergroot (elke pixel `f`×`f`), voor voorbeeldplaatjes.
    pub fn vergroot(&self, f: u32) -> Beeld {
        let mut v = Beeld::nieuw(self.b * f, self.h * f);
        for y in 0..v.h {
            for x in 0..v.b {
                v.px[(y * v.b + x) as usize] = self.px[((y / f) * self.b + x / f) as usize];
            }
        }
        v
    }

    pub fn tekst(&mut self, t: &str, x: i32, y: i32, font: &MonoFont, kleur: Rgb888) {
        let _ = Text::with_baseline(t, Point::new(x, y), MonoTextStyle::new(font, kleur), Baseline::Top).draw(self);
    }

    pub fn vlak(&mut self, x: i32, y: i32, b: u32, h: u32, kleur: Rgb888) {
        let _ = Rectangle::new(Point::new(x, y), Size::new(b, h)).into_styled(PrimitiveStyle::with_fill(kleur)).draw(self);
    }
}

impl OriginDimensions for Beeld {
    fn size(&self) -> Size {
        Size::new(self.b, self.h)
    }
}

impl DrawTarget for Beeld {
    type Color = Rgb888;
    type Error = core::convert::Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb888>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
        for Pixel(p, c) in pixels {
            if p.x >= 0 && p.y >= 0 && (p.x as u32) < self.b && (p.y as u32) < self.h {
                self.px[(p.y as u32 * self.b + p.x as u32) as usize] = [c.r(), c.g(), c.b()];
            }
        }
        Ok(())
    }
}

/// Bewegend beeld als GIF (oneindig herhalen); `cs` = honderdsten van een seconde per beeld.
pub fn gif(beelden: &[Beeld], cs: u16) -> Vec<u8> {
    let (b, h) = (beelden[0].b as u16, beelden[0].h as u16);
    // Eén palet voor alle beelden (weinig kleuren: tekst en balken)
    let mut palet: Vec<[u8; 3]> = Vec::new();
    for p in beelden.iter().flat_map(|f| f.px.iter()) {
        if !palet.contains(p) && palet.len() < 256 {
            palet.push(*p);
        }
    }
    while palet.len() < 2 {
        palet.push([0; 3]);
    }
    let mut uit = Vec::new();
    {
        let mut e = gif::Encoder::new(&mut uit, b, h, &palet.concat()).expect("gif-kop");
        e.set_repeat(gif::Repeat::Infinite).expect("gif-herhaling");
        for f in beelden {
            let idx: Vec<u8> = f.px.iter().map(|p| palet.iter().position(|q| q == p).unwrap_or(0) as u8).collect();
            let mut fr = gif::Frame::from_indexed_pixels(b, h, idx, None);
            fr.delay = cs;
            e.write_frame(&fr).expect("gif-beeld");
        }
    }
    uit
}

pub const WIT: Rgb888 = Rgb888::new(230, 230, 230);
pub const GRIJS: Rgb888 = Rgb888::new(90, 90, 110);
pub const GROEN: Rgb888 = Rgb888::new(0, 190, 60);
pub const ORANJE: Rgb888 = Rgb888::new(240, 140, 0);
pub const ROOD: Rgb888 = Rgb888::new(230, 20, 20);
pub const BLAUW: Rgb888 = Rgb888::new(40, 110, 255);
pub const GEEL: Rgb888 = Rgb888::new(240, 210, 0);

pub fn discipline_kleur(d: &str) -> Rgb888 {
    match d {
        "brandweer" => ROOD,
        "ambulance" => GEEL,
        "politie" => BLAUW,
        "knrm" => ORANJE,
        _ => WIT,
    }
}

/// UPS-gegevens voor het scherm.
#[derive(Clone, PartialEq, Default)]
pub struct Ups {
    pub accu: Option<f64>,
    pub watt: Option<f64>,
    pub op_accu: bool,
}

const DAGEN: [&str; 7] = ["ma", "di", "wo", "do", "vr", "za", "zo"];

/// Statusscherm 32×32: tijd, datum, servers (blokjes), UPS. Grotere schermen: alles linksboven.
pub fn status(nu: chrono::NaiveDateTime, servers: &[(String, Option<bool>)], ups: Option<&Ups>, knipper: bool) -> Beeld {
    use chrono::{Datelike, Timelike};
    let mut s = Beeld::nieuw(32, 32);
    let dubbelepunt = if knipper { ':' } else { ' ' };
    s.tekst(&format!("{:02}{dubbelepunt}{:02}", nu.hour(), nu.minute()), 1, 0, &FONT_6X10, WIT);
    let dag = DAGEN[nu.weekday().num_days_from_monday() as usize];
    s.tekst(&format!("{dag}{:>3}/{:<2}", nu.day(), nu.month()), 0, 11, &FONT_4X6, GRIJS);
    // Servers: blokjes van 4×4 met 1 pixel tussenruimte, gecentreerd
    let n = servers.len().min(6) as i32;
    let x0 = (32 - (n * 5 - 1)) / 2;
    for (i, (_, ok)) in servers.iter().take(6).enumerate() {
        let k = match ok {
            Some(true) => GROEN,
            Some(false) => ROOD,
            None => GRIJS,
        };
        s.vlak(x0 + i as i32 * 5, 18, 4, 4, k);
    }
    // UPS: tekst + accubalk
    if let Some(u) = ups {
        let kleur = if u.op_accu { ORANJE } else { GROEN };
        let accu = u.accu.map_or("--".into(), |a| format!("{a:.0}%"));
        let watt = u.watt.map_or(String::new(), |w| format!("{w:.0}W"));
        s.tekst(&format!("{accu:<4}{watt:>4}"), 0, 24, &FONT_4X6, kleur);
        let vol = ((u.accu.unwrap_or(0.0) / 100.0) * 32.0).round().clamp(0.0, 32.0) as u32;
        s.vlak(0, 30, 32, 2, Rgb888::new(30, 30, 30));
        let balk = match u.accu.unwrap_or(0.0) {
            a if a < 30.0 => ROOD,
            a if a < 70.0 => ORANJE,
            _ => GROEN,
        };
        s.vlak(0, 30, vol, 2, balk);
    } else {
        s.tekst("UPS ?", 0, 24, &FONT_4X6, GRIJS);
    }
    s
}

/// Lichtkrant: kop (stilstaand, bovenaan) en tekst die van rechts naar links schuift.
pub fn lichtkrant(b: u32, h: u32, kop: &str, kopkleur: Rgb888, tekst: &str, kleur: Rgb888, stap: i32) -> Vec<Beeld> {
    let breedte = tekst.chars().count() as i32 * 6;
    let ty = (h as i32 - 10) / 2 + 4;
    let mut uit = Vec::new();
    let mut x = b as i32;
    while x > -breedte {
        let mut f = Beeld::nieuw(b, h);
        if !kop.is_empty() {
            f.vlak(0, 0, b, 10, kopkleur);
            f.tekst(kop, 1, 0, &FONT_6X10, Rgb888::BLACK);
        }
        f.tekst(tekst, x, ty, &FONT_6X10, kleur);
        uit.push(f);
        x -= stap;
    }
    uit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voorbeelden() {
        let nu = chrono::NaiveDate::from_ymd_opt(2026, 11, 4).unwrap().and_hms_opt(8, 37, 0).unwrap();
        let servers: Vec<(String, Option<bool>)> =
            ["bee", "slachtedyk", "hetzner", "ha", "db", "pbs"].iter().enumerate().map(|(i, n)| (n.to_string(), Some(i != 2))).collect();
        let s = status(nu, &servers, Some(&Ups { accu: Some(100.0), watt: Some(42.0), op_accu: false }), true);
        let doel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::write(doel.join("ledblok-status.png"), s.vergroot(10).png()).unwrap();
        let k = lichtkrant(32, 32, "P1", ROOD, "Brand woning Sneek", discipline_kleur("brandweer"), 2);
        assert!(k.len() > 50);
        std::fs::write(doel.join("ledblok-krant.png"), k[12].vergroot(10).png()).unwrap();
        assert!(gif(&k, 5).len() < 60_000, "{}", gif(&k, 5).len());
        assert!(s.png().len() < 2000);
    }
}
