//! Belastung in Farbe: Vergleichsspannung auf der Oberfläche, in Stufen von Blau bis Rot.
//!
//! SolidCraft kennt Farben nur je Körper. Darum wird die Haut an den Stufengrenzen sauber
//! zerschnitten, und jede Stufe ist ein eigenes Netz.

use crate::fem::U;
use crate::form::{Gitternetz, mises, weich, zelt};
use crate::gitter::V;
use crate::kern::{Netz, Raster, gltf_viele};
use serde_json::Value;
use std::collections::HashMap;

pub const STUFEN: usize = 10;

/// Spannung im Raum, leicht gemittelt: einzelne Würfelecken rechnen immer zu hoch.
pub struct Belastung {
    r: Raster,
    /// Spannung mal Gewicht und Gewicht je Würfel; geteilt wird erst beim Ablesen
    wert: Vec<f32>,
    da: Vec<f32>,
}

impl Belastung {
    /// An jeder Stelle zählt der schlimmste Lastfall.
    pub fn neu(g: &Gitternetz, u: &[U], da: &[bool]) -> Belastung {
        let mut b = Belastung { r: g.r, wert: vec![0.0; g.r.anzahl()], da: vec![0.0; g.r.anzahl()] };
        for (i, _) in da.iter().enumerate().filter(|(i, d)| **d && !g.nachbar.get(*i).is_some_and(|n| *n)) {
            let k = g.aktiv[i] as usize;
            b.wert[k] = u.iter().map(|u| mises(g, u, i)).fold(0.0, f32::max) / (g.r.h * g.r.h);
            b.da[k] = 1.0;
        }
        zelt(&mut b.wert, g.r.n, 2.0);
        zelt(&mut b.da, g.r.n, 2.0);
        b
    }

    /// Spannung (MPa) an einem Punkt der Oberfläche
    pub fn an(&self, p: V) -> f32 {
        let d = weich(&self.r, &self.da, p);
        if d > 1e-4 { weich(&self.r, &self.wert, p) / d } else { 0.0 }
    }

    /// Färbt die Form ein: je Stufe ein Netz, dazu die Spannung (MPa), ab der es Rot ist.
    pub fn einfaerben(&self, netz: &Netz) -> (Vec<Netz>, f32) {
        let w: Vec<f32> = netz.p.iter().map(|p| self.an(*p)).collect();
        // Ein halbes Prozent der Fläche darf über der Skala liegen, sonst macht eine einzige
        // scharfe Ecke alles andere blau
        let mut nach: Vec<(f32, f64)> = (0..netz.d.len()).map(|i| (netz.d[i].iter().map(|k| w[*k as usize]).sum::<f32>() / 3.0, netz.inhalt(&[i]) as f64)).collect();
        nach.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut rest = 0.005 * nach.iter().map(|x| x.1).sum::<f64>();
        let oben = nach.iter().find(|x| { rest -= x.1; rest <= 0.0 }).map_or(0.0, |x| x.0).max(1e-6);
        let rot = oben * (STUFEN - 1) as f32 / STUFEN as f32;
        let t: Vec<f32> = w.iter().map(|w| w / oben * STUFEN as f32).collect();
        (stufen(netz, &t), rot)
    }
}

/// Zahl mit so vielen Stellen, dass man Stufen auseinanderhalten kann
pub fn zahl(x: f32) -> String {
    let s = if x >= 100.0 { format!("{x:.0}") } else if x >= 1.0 { format!("{x:.1}") } else if x >= 0.1 { format!("{x:.2}") } else { format!("{x:.3}") };
    if cfg!(feature = "englisch") { s } else { s.replace('.', ",") }
}

/// Fertige Dateien der eingefärbten Form und die Spannung (MPa), ab der es Rot ist. Die Namen der
/// Körper sind zugleich die Farbskala.
pub fn dateien(b: &Belastung, netz: &Netz, stamm: &str) -> (Value, Vec<Vec<u8>>, f32) {
    let (stufen, rot) = b.einfaerben(netz);
    let schritt = rot / (STUFEN - 1) as f32;
    let teile: Vec<_> = stufen.iter().enumerate().filter(|(_, n)| !n.d.is_empty()).map(|(i, n)| {
        let name = if i + 1 == STUFEN { tx!("{} über {} MPa", "{} above {} MPa", i + 1, zahl(rot)) } else { tx!("{} bis {} MPa", "{} up to {} MPa", i + 1, zahl(schritt * (i + 1) as f32)) };
        (name, n, Some(farbe(i)))
    }).collect();
    let (kopf, d) = gltf_viele(&teile, stamm);
    (kopf, d, rot)
}

/// Zerschneidet das Netz dort, wo `t` (Wert je Punkt) eine ganze Zahl erreicht.
fn stufen(netz: &Netz, t: &[f32]) -> Vec<Netz> {
    let mut aus = vec![Netz::default(); STUFEN];
    // Punkte je Stufe nur einmal: eigene Ecken und Schnittpunkte auf Kanten
    let mut schon: Vec<HashMap<(u32, u32, u8), u32>> = vec![HashMap::new(); STUFEN];
    for d in &netz.d {
        let [lo, hi] = [f32::min, f32::max].map(|f| d.iter().map(|k| t[*k as usize]).reduce(f).unwrap_or(0.0));
        let stufe = |x: f32| (x.max(0.0) as usize).min(STUFEN - 1);
        for s in stufe(lo)..=stufe(hi) {
            // Vieleck aus (Kante a-b, Grenze); a == b ist eine Ecke
            let mut v: Vec<(u32, u32, u8)> = Vec::with_capacity(5);
            for k in 0..3 {
                let (a, b) = (d[k], d[(k + 1) % 3]);
                let (x, y) = (t[a as usize], t[b as usize]);
                let (u, o) = (if s == 0 { f32::MIN } else { s as f32 }, if s + 1 == STUFEN { f32::MAX } else { (s + 1) as f32 });
                if x >= u && x <= o {
                    v.push((a, a, 0));
                }
                let mut quer = |g: f32, n: u8| if (x < g && y > g) || (x > g && y < g) { v.push((a.min(b), a.max(b), n)) };
                if x < y { quer(u, s as u8); quer(o, s as u8 + 1) } else { quer(o, s as u8 + 1); quer(u, s as u8) }
            }
            if v.len() < 3 {
                continue;
            }
            let ziel = &mut aus[s];
            let ix: Vec<u32> = v.iter().map(|e| *schon[s].entry(*e).or_insert_with(|| {
                let (p, q) = (netz.p[e.0 as usize], netz.p[e.1 as usize]);
                let f = if e.0 == e.1 { 0.0 } else { (f32::from(e.2) - t[e.0 as usize]) / (t[e.1 as usize] - t[e.0 as usize]) };
                ziel.p.push([0, 1, 2].map(|i| p[i] + f * (q[i] - p[i])));
                ziel.p.len() as u32 - 1
            })).collect();
            (1..ix.len() - 1).for_each(|i| ziel.d.push([ix[0], ix[i], ix[i + 1]]));
        }
    }
    aus
}

/// Farbe einer Stufe (Rot, Grün, Blau, linear wie in glTF): Blau, Türkis, Grün, Gelb, Rot
pub fn farbe(stufe: usize) -> [f32; 3] {
    let h = 4.0 * (1.0 - stufe as f32 / (STUFEN - 1) as f32);
    let k = |x: f32| (0.08 + 0.87 * x.clamp(0.0, 1.0)).powf(2.2);
    [k(2.0 - h), k(if h < 2.0 { h } else { 4.0 - h }), k(h - 2.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen_decken_alles_ab() {
        let teil = crate::kern::tests::quader([0.0; 3], [100.0, 20.0, 40.0]);
        // Schräger Verlauf über Kanten und Ecken hinweg, auch genau auf den Grenzen
        let t: Vec<f32> = teil.p.iter().map(|p| p[0] * 0.09 + p[1] * 0.05).collect();
        let s = stufen(&teil, &t);
        let ganz = |n: &Netz| n.inhalt(&(0..n.d.len()).collect::<Vec<_>>()) as f64;
        assert!((s.iter().map(ganz).sum::<f64>() / ganz(&teil) - 1.0).abs() < 1e-4);
        for (i, n) in s.iter().enumerate() {
            assert!(!n.d.is_empty());
            for p in &n.p {
                let w = p[0] * 0.09 + p[1] * 0.05;
                assert!((i == 0 || w > i as f32 - 1e-3) && (i + 1 == STUFEN || w < i as f32 + 1.001), "{i} {w}");
            }
        }
        // Alle Stücke zeigen noch nach außen: zusammen ergeben sie das Volumen
        assert!((s.iter().map(Netz::volumen).sum::<f64>() / teil.volumen() - 1.0).abs() < 1e-4);
    }
}
