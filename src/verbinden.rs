//! Lager verbinden: generatives Design ohne gezeichneten Bauraum.
//!
//! Gewählt werden nur die Lager (Achsen, Bolzen) und was im Weg ist. Den Block drumherum legt
//! die Rechnung selbst an. Erst wird darin grob gerechnet, dann fein nur noch dort, wo die
//! Streben wirklich laufen; sonst wären die Würfel im großen Block viel zu grob.

use crate::bau::DREIECKE;
use crate::fem::{Loeser, U, ecken};
use crate::form::{Form, Formauftrag, Gitternetz, weich, zelt};
use crate::gitter::V;
use crate::kern::{Genau, Netz, Raster, Stelle, dot, kreuz, sub};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// Runder Bolzen: Mitte, Achse (Länge 1), halbe Länge, Radius
#[derive(Clone, Copy, Debug)]
pub struct Zylinder {
    pub m: V,
    pub a: V,
    pub l: f32,
    pub r: f32,
}

impl Zylinder {
    /// Erkennt am Netz, ob der ganze Körper in einer seiner Zylinderflächen (Achse, Punkt
    /// darauf, Radius) steckt.
    pub fn erkennen(netz: &Netz, flaechen: &[(V, V, f32)]) -> Option<Zylinder> {
        let (a, o, r) = *flaechen.iter().max_by(|x, y| x.2.total_cmp(&y.2))?;
        let lang = dot(a, a).sqrt();
        let a = a.map(|x| x / lang);
        let (mut u, mut v) = (f32::MAX, f32::MIN);
        for p in &netz.p {
            let d = sub(*p, o);
            let t = dot(d, a);
            if (dot(d, d) - t * t).max(0.0).sqrt() > r + 0.02 + 0.002 * r {
                return None;
            }
            (u, v) = (u.min(t), v.max(t));
        }
        // Schmale Reste eines Zylinders (abgeflacht, halbiert) sind kein Bolzen
        let voll = std::f32::consts::PI * r * r * (v - u);
        if netz.volumen() as f32 <= 0.2 * voll {
            return None;
        }
        Some(Zylinder { m: [0, 1, 2].map(|k| o[k] + 0.5 * (u + v) * a[k]), a, l: 0.5 * (v - u), r })
    }

    /// (Abstand zur Achse, Abstand zur Mitte entlang der Achse)
    fn lage(&self, p: V) -> (f32, f32) {
        let d = sub(p, self.m);
        let t = dot(d, self.a);
        ((dot(d, d) - t * t).max(0.0).sqrt(), t.abs())
    }
}

pub struct Lager {
    pub name: String,
    pub netz: Netz,
    /// `None`: kein Bolzen, dann bleibt rundum Material stehen
    pub rund: Option<Zylinder>,
}

pub enum Menge {
    /// Passend zur Länge der Verbindungen, 1 = mittel
    Streben(f32),
    /// mm³
    Volumen(f32),
}

pub struct Auftrag {
    pub lager: Vec<Lager>,
    /// Nummern der Lager, die festsitzen
    pub fest: Vec<usize>,
    /// Jede Kraft (N) mit den Lagern, an denen sie zieht
    pub lasten: Vec<(Vec<usize>, V)>,
    pub hindernisse: Vec<Netz>,
    /// Luft zu den Hindernissen (mm)
    pub abstand: f32,
    /// Material rund um jedes Lager (mm)
    pub rand: f32,
    pub dicke: f32,
    pub menge: Menge,
    /// Vor und hinter runden Lagern frei halten, damit der Bolzen hineinpasst
    pub zugang: bool,
    /// Nicht über die gemeinsame Auflagefläche der festen Lager hinaus wachsen
    pub eben: bool,
    /// Spiegelgleich in X, Y, Z (Ebene durch die Mitte aller Lager)
    pub gleich: [bool; 3],
    /// So weit darf das Teil über die Lager hinausgehen (mm), 0 = selbst wählen
    pub platz: f32,
    pub elemente: usize,
    pub runden: usize,
    pub e_modul: f32,
}

/// Abstandsfeld eines Körpers mit Vorzeichen, auch außerhalb seines Rasters brauchbar.
struct Feld {
    r: Raster,
    d: Vec<f32>,
}

impl Feld {
    fn neu(netz: &Netz, kasten: (V, V), punkte: f32) -> Feld {
        let raum: f32 = (0..3).map(|k| kasten.1[k] - kasten.0[k]).product();
        let r = Raster::um(kasten, (raum / punkte).cbrt().max(0.05));
        let mut d = r.abstand(&(0..netz.d.len()).map(|i| netz.ecken(i)).collect::<Vec<_>>()).0;
        r.vorzeichen(netz, &mut d);
        Feld { r, d }
    }

    fn lesen(&self, p: V) -> f32 {
        let q = [0, 1, 2].map(|k| p[k].clamp(self.r.o[k], self.r.o[k] + (self.r.n[k] - 1) as f32 * self.r.h));
        let w = sub(p, q);
        self.r.lesen(&self.d, q) + dot(w, w).sqrt()
    }
}

/// Alles, was fest vorgegeben ist: wo Material sein muss und wo keins sein darf.
struct Raum<'a> {
    a: &'a Auftrag,
    kasten: (V, V),
    /// Je Lager ohne runde Form
    koerper: Vec<Option<Feld>>,
    /// Abstand zum nächsten Hindernis und wie viel davon frei bleibt
    weg: Option<Feld>,
    luft: f32,
    /// Zusätzliche Stege zu Lagern, die sonst in der Luft hingen: Punkte und Radius
    stege: Vec<(V, V, f32)>,
    /// Auflagefläche: Richtung nach außen und Lage entlang davon
    auflage: Option<(V, f32)>,
    /// Mitte aller Lager, dort liegen die Spiegelebenen
    mitte: V,
}

fn strecke(p: V, a: V, b: V) -> f32 {
    let (ab, ap) = (sub(b, a), sub(p, a));
    let t = (dot(ap, ab) / dot(ab, ab).max(1e-12)).clamp(0.0, 1.0);
    let d = [0, 1, 2].map(|k| ap[k] - t * ab[k]);
    dot(d, d).sqrt()
}

impl Raum<'_> {
    /// Abstand zum Lager selbst
    fn lager(&self, i: usize, p: V) -> f32 {
        match (&self.a.lager[i].rund, &self.koerper[i]) {
            (Some(z), _) => { let (q, t) = z.lage(p); (q - z.r).max(t - z.l) }
            (_, Some(f)) => f.lesen(p),
            _ => f32::MAX,
        }
    }

    /// Material um das Lager (negativ = drin), das Loch darin zählt mit
    fn auge(&self, i: usize, p: V) -> f32 {
        match &self.a.lager[i].rund {
            Some(z) => { let (q, t) = z.lage(p); (q - z.r - self.a.rand).max(t - z.l) }
            None => self.lager(i, p) - self.a.rand,
        }
    }

    /// Von `p` aus der nächste Punkt gut in der Wand des Lagers
    fn ins_auge(&self, i: usize, p: V) -> V {
        let mut p = p;
        for _ in 0..40 {
            let f = |q: V| self.auge(i, q).max(-self.lager(i, q)) + 0.4 * self.a.rand;
            let d = f(p);
            if d <= 0.0 {
                break;
            }
            let e = 0.05;
            let g = [0, 1, 2].map(|k| { let (mut a, mut b) = (p, p); a[k] += e; b[k] -= e; (f(a) - f(b)) / (2.0 * e) });
            p = [0, 1, 2].map(|k| p[k] - 0.7 * d * g[k]);
        }
        p
    }

    fn augen(&self, p: V) -> f32 { (0..self.a.lager.len()).map(|i| self.auge(i, p)).fold(f32::MAX, f32::min) }

    /// Muss Material sein, soweit es nicht im Weg ist (negativ = ja)
    fn muss(&self, p: V) -> f32 { self.stege.iter().map(|s| strecke(p, s.0, s.1) - s.2).fold(self.augen(p), f32::min) }

    /// Darf kein Material sein (positiv = verboten)
    fn hart(&self, p: V) -> f32 {
        self.genau(p).max(self.frei(p))
    }

    /// Was nur frei bleiben muss: Zugang zu den Bohrungen und Hindernisse (positiv = verboten)
    fn frei(&self, p: V) -> f32 {
        let zugang = (0..self.a.lager.len()).map(|i| -self.davor(i, p)).fold(f32::MIN, f32::max);
        // Auf beiden Seiten der Spiegelebenen gilt dasselbe Hindernis
        self.weg.as_ref().map_or(zugang, |w| self.bilder(p).map(|q| self.luft - w.lesen(q)).fold(zugang, f32::max))
    }

    /// Der Punkt und seine Spiegelbilder
    fn bilder(&self, p: V) -> impl Iterator<Item = V> + '_ {
        let g = self.a.gleich;
        (0..8usize).filter(move |m| (0..3).all(|k| m >> k & 1 == 0 || g[k]))
            .map(move |m| [0, 1, 2].map(|k| if m >> k & 1 == 1 { 2.0 * self.mitte[k] - p[k] } else { p[k] }))
    }

    /// Freier Zugang vor und hinter einer runden Bohrung (negativ = drin)
    fn davor(&self, i: usize, p: V) -> f32 {
        match &self.a.lager[i].rund {
            Some(z) if self.a.zugang => {
                let (q, t) = z.lage(p);
                let davor = (q - z.r - self.a.rand).max(z.l - t);
                // Das Auge eines anderen Lagers geht vor
                (0..self.a.lager.len()).filter(|j| *j != i).map(|j| -self.auge(j, p)).fold(davor, f32::max)
            }
            _ => f32::MAX,
        }
    }

    /// Dasselbe ohne die Hindernisse: Flächen, die ganz genau stimmen müssen
    fn genau(&self, p: V) -> f32 {
        let mut h = (0..3).map(|k| (self.kasten.0[k] - p[k]).max(p[k] - self.kasten.1[k])).fold(f32::MIN, f32::max);
        if let Some((n, t)) = self.auflage {
            h = h.max(dot(n, p) - t);
        }
        for (i, l) in self.a.lager.iter().enumerate() {
            let loch = match &l.rund {
                Some(z) if self.a.zugang => {
                    let (q, t) = z.lage(p);
                    let davor = self.davor(i, p);
                    // Die Seitenwand des Zugangs zählt hier nicht: messerscharf geschnitten franst
                    // sie in der runden Form aus
                    if davor < q - z.r && z.l - t > q - z.r - self.a.rand { davor } else { q - z.r }
                }
                _ => self.lager(i, p),
            };
            h = h.max(-loch);
        }
        h
    }
}

fn mitte_von(r: &Raster, i: usize) -> V { r.ort(i % r.n[0], i / r.n[0] % r.n[1], i / (r.n[0] * r.n[1])) }

/// Nachbarn eines Würfels: Nummer und Schrittlänge
fn nachbarn(n: [usize; 3], i: usize, ecken: bool, mut f: impl FnMut(usize, f32)) {
    let c = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
    for q in (0..27).filter(|q| *q != 13) {
        let d = [q % 3, q / 3 % 3, q / 9];
        let schritte = d.iter().filter(|x| **x != 1).count();
        if (ecken || schritte == 1) && (0..3).all(|k| c[k] + d[k] >= 1 && c[k] + d[k] <= n[k]) {
            f(c[0] + d[0] - 1 + n[0] * (c[1] + d[1] - 1 + n[1] * (c[2] + d[2] - 1)), (schritte as f32).sqrt());
        }
    }
}

/// Alle Würfel, die von `start` aus über Seitenflächen erreichbar sind.
fn fluten(n: [usize; 3], frei: &[bool], start: impl Iterator<Item = usize>) -> Vec<bool> {
    let mut da = vec![false; frei.len()];
    let mut offen: Vec<usize> = start.filter(|i| frei[*i]).collect();
    offen.iter().for_each(|i| da[*i] = true);
    while let Some(i) = offen.pop() {
        nachbarn(n, i, false, |j, _| if frei[j] && !da[j] {
            da[j] = true;
            offen.push(j);
        });
    }
    da
}

/// Günstigste Wege durch freie Würfel (Kosten 0 = gesperrt): Länge in Würfeln und Vorgänger.
fn wege(n: [usize; 3], kosten: &[f32], start: &[usize]) -> (Vec<f32>, Vec<u32>) {
    let (mut d, mut von) = (vec![f32::MAX; kosten.len()], vec![u32::MAX; kosten.len()]);
    let mut offen = BinaryHeap::new();
    for i in start {
        d[*i] = 0.0;
        offen.push(Reverse((0u32, *i)));
    }
    while let Some(Reverse((w, i))) = offen.pop() {
        if w as f32 > d[i] * 1000.0 + 1.0 {
            continue;
        }
        let hier = d[i];
        nachbarn(n, i, true, |j, s| if kosten[j] > 0.0 && hier + s * kosten[j] < d[j] - 1e-4 {
            d[j] = hier + s * kosten[j];
            von[j] = i as u32;
            offen.push(Reverse(((d[j] * 1000.0) as u32, j)));
        });
    }
    (d, von)
}

/// Ein Rechenraster mit allem, was die Lager betrifft.
struct Stufe {
    g: Gitternetz,
    fest: Vec<bool>,
    lasten: Vec<U>,
    /// Würfel an jedem Lager (Nummern im vollen Kasten)
    an: Vec<Vec<usize>>,
}

/// Behält nur, worin ein voller Block aus `k`³ Würfeln Platz hat.
fn sieben(n: [usize; 3], stoff: &[bool], k: usize) -> Vec<bool> {
    let mut aus = vec![false; stoff.len()];
    let ort = |x: usize, y: usize, z: usize| x + n[0] * (y + n[1] * z);
    let block = || (0..k * k * k).map(|i| (i % k, i / k % k, i / (k * k)));
    for z in 0..(n[2] + 1).saturating_sub(k) {
        for y in 0..(n[1] + 1).saturating_sub(k) {
            for x in 0..(n[0] + 1).saturating_sub(k) {
                if stoff[ort(x, y, z)] && block().all(|(a, b, c)| stoff[ort(x + a, y + b, z + c)]) {
                    block().for_each(|(a, b, c)| aus[ort(x + a, y + b, z + c)] = true);
                }
            }
        }
    }
    aus
}

impl Auftrag {
    /// Gemeinsame Stirnfläche der festen Lager, wenn alles andere auf einer Seite davon liegt:
    /// darauf steht das Teil, also wächst dort nichts hinaus.
    fn auflage(&self) -> Option<(V, f32)> {
        let z: Vec<Zylinder> = self.fest.iter().map(|i| self.lager[*i].rund).collect::<Option<_>>()?;
        if !self.eben || z.len() < 2 || z.iter().any(|x| dot(x.a, z[0].a).abs() < 0.9995) {
            return None;
        }
        let seiten: Vec<(V, f32)> = [1.0f32, -1.0].iter().map(|s| z[0].a.map(|x| x * s)).filter_map(|n| {
            let t = dot(n, z[0].m) + z[0].l;
            let gleich = z.iter().all(|x| (dot(n, x.m) + x.l - t).abs() < 0.05);
            (gleich && self.lager.iter().all(|l| l.netz.p.iter().all(|p| dot(n, *p) < t + 0.05))).then_some((n, t))
        }).collect();
        // Liegen alle Lager in einer Ebene, ist keine Seite die Auflage
        (seiten.len() == 1).then(|| seiten[0])
    }

    /// Kasten um alle Lager
    fn lager_kasten(&self) -> (V, V) {
        self.lager.iter().map(|l| l.netz.kasten()).reduce(|a, b| ([0, 1, 2].map(|k| a.0[k].min(b.0[k])), [0, 1, 2].map(|k| a.1[k].max(b.1[k])))).unwrap_or_default()
    }

    /// Symmetrie geht nur, wenn zu jedem Lager auf der anderen Seite ein gleiches liegt.
    fn gleich_pruefen(&self) -> Result<(), String> {
        let k = self.lager_kasten();
        for a in (0..3).filter(|a| self.gleich[*a]) {
            let um = |b: (V, V)| { let (mut b, m) = (b, k.0[a] + k.1[a]); (b.0[a], b.1[a]) = (m - b.1[a], m - b.0[a]); b };
            let passt = |x: (V, V), y: (V, V)| (0..3).all(|i| (x.0[i] - y.0[i]).abs() < 0.1 && (x.1[i] - y.1[i]).abs() < 0.1);
            if let Some(l) = self.lager.iter().find(|l| !self.lager.iter().any(|m| passt(um(l.netz.kasten()), m.netz.kasten()))) {
                return Err(tx!("In {}-Richtung geht es nicht spiegelgleich: „{}“ hat auf der anderen Seite kein Gegenstück. Diese Symmetrie ausschalten oder das Lager passend verschieben.", "The part cannot be mirrored in {}: “{}” has no counterpart on the other side. Turn off this symmetry or move the bearing.", ["X", "Y", "Z"][a], l.name));
            }
        }
        Ok(())
    }

    fn raum(&self, mit_hindernis: bool) -> Raum<'_> {
        let mut k = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut dazu = |b: (V, V), m: f32| (0..3).for_each(|a| {
            k.0[a] = k.0[a].min(b.0[a] - m);
            k.1[a] = k.1[a].max(b.1[a] + m);
        });
        self.lager.iter().for_each(|l| dazu(l.netz.kasten(), self.rand));
        let mitte = { let k = self.lager_kasten(); [0, 1, 2].map(|a| 0.5 * (k.0[a] + k.1[a])) };
        let platz = |k: &(V, V)| if self.platz > 0.0 { self.platz } else {
            let d = sub(k.1, k.0);
            (0.22 * dot(d, d).sqrt()).max(3.0 * self.dicke)
        };
        if mit_hindernis {
            self.hindernisse.iter().for_each(|h| dazu(h.kasten(), self.abstand));
        }
        if mit_hindernis {
            // Die Spiegelebenen bleiben in der Mitte
            (0..3).filter(|a| self.gleich[*a]).for_each(|a| {
                let w = (k.1[a] - mitte[a]).max(mitte[a] - k.0[a]);
                (k.0[a], k.1[a]) = (mitte[a] - w, mitte[a] + w);
            });
        }
        let m = if mit_hindernis { platz(&k).max(3.0 * self.dicke) } else { platz(&k) };
        let kasten = (k.0.map(|x| x - m), k.1.map(|x| x + m));
        let weit = |b: (V, V), m: f32| (b.0.map(|x| x - m), b.1.map(|x| x + m));
        let mut weg: Option<Feld> = None;
        for h in &self.hindernisse {
            let f = Feld::neu(h, weit(kasten, self.abstand + 2.0), 1_200_000.0);
            match &mut weg {
                Some(w) => w.d.iter_mut().zip(f.d).for_each(|(a, b)| *a = a.min(b)),
                None => weg = Some(f),
            }
        }
        let koerper = self.lager.iter().map(|l| match l.rund {
            Some(_) => None,
            None => Some(Feld::neu(&l.netz, weit(l.netz.kasten(), self.rand + 2.0), 300_000.0)),
        }).collect();
        Raum { a: self, kasten, koerper, weg, luft: self.abstand, stege: Vec::new(), auflage: self.auflage(), mitte }
    }

    /// Volumen der Augen (mm³), das wirklich Platz hat, je Lager. Fehler, wenn eins im Weg steht.
    fn augen_volumen(&self, raum: &Raum) -> Result<Vec<f32>, String> {
        self.lager.iter().enumerate().map(|(i, l)| {
            let (lo, hi) = l.netz.kasten();
            let (lo, hi) = (lo.map(|x| x - self.rand), hi.map(|x| x + self.rand));
            const N: usize = 44;
            let s = [0, 1, 2].map(|k| (hi[k] - lo[k]) / N as f32);
            let (mut soll, mut ist) = (0usize, 0usize);
            for z in 0..N * N * N {
                let c = [z % N, z / N % N, z / (N * N)];
                let p = [0, 1, 2].map(|k| lo[k] + (c[k] as f32 + 0.5) * s[k]);
                if raum.auge(i, p) < 0.0 && raum.lager(i, p) > 0.0 {
                    soll += 1;
                    ist += usize::from(raum.hart(p) < 0.0);
                }
            }
            if ist * 2 < soll {
                return Err(tx!("Um „{}“ ist kein Platz für Material: es steckt im Hindernis, zu dicht daran oder in einem anderen Lager. Das Lager verschieben oder den Abstand verkleinern.", "There is no room for material around “{}”: it sits inside the obstacle, too close to it or inside another bearing. Move the bearing or reduce the clearance.", l.name));
            }
            Ok(ist as f32 * s[0] * s[1] * s[2])
        }).collect()
    }

    /// Zerlegt den Kasten in Würfel. `erlaubt` schränkt den Raum weiter ein.
    fn stufe(&self, raum: &Raum, kasten: (V, V), h: f32, erlaubt: impl Fn(V) -> bool) -> Result<Stufe, String> {
        let n = [0, 1, 2].map(|k| ((kasten.1[k] - kasten.0[k]) / h).ceil().max(2.0) as usize);
        let o = [0, 1, 2].map(|k| 0.5 * (kasten.0[k] + kasten.1[k]) - 0.5 * (n[k] - 1) as f32 * h);
        let r = Raster { o, h, n };
        let frei: Vec<bool> = (0..r.anzahl()).map(|i| { let p = mitte_von(&r, i); raum.hart(p) < 0.0 && (raum.muss(p) < 0.0 || erlaubt(p)) }).collect();
        // Würfel am Lager: alle, die ihm etwa so nah sind wie der nächste
        let an: Vec<Vec<usize>> = (0..self.lager.len()).map(|i| {
            let nah: Vec<(usize, f32)> = (0..frei.len()).filter(|z| frei[*z]).filter_map(|z| {
                let p = mitte_von(&r, z);
                let d = raum.lager(i, p);
                (d < 3.0 * h && raum.auge(i, p) < 0.9 * h).then_some((z, d))
            }).collect();
            let min = nah.iter().map(|x| x.1).fold(f32::MAX, f32::min);
            nah.into_iter().filter(|x| x.1 < min + 0.9 * h).map(|x| x.0).collect()
        }).collect();
        if let Some(i) = an.iter().position(Vec::is_empty) {
            return Err(tx!("Um „{}“ ist zu wenig Platz für diese Rechnung.", "There is too little room around “{}” for this calculation.", self.lager[i].name));
        }
        let erreichbar = fluten(n, &frei, an[0].iter().copied());
        if an.iter().any(|a| !a.iter().any(|i| erreichbar[*i])) {
            return Err(String::new());
        }
        let an: Vec<Vec<usize>> = an.into_iter().map(|a| a.into_iter().filter(|i| erreichbar[*i]).collect()).collect();
        let aktiv: Vec<u32> = (0..frei.len()).filter(|i| erreichbar[*i]).map(|i| i as u32).collect();
        let (ny, nz) = (n[0] + 1, (n[0] + 1) * (n[1] + 1));
        let erster = |i: usize| i % n[0] + ny * (i / n[0] % n[1]) + nz * (i / (n[0] * n[1]));
        let knoten: Vec<u32> = aktiv.iter().map(|i| erster(*i as usize) as u32).collect();
        let anzahl = nz * (n[2] + 1);
        let v = ecken(n);
        // Knoten auf der Lagerwand
        let rk = Raster { o: o.map(|x| x - 0.5 * h), h, n: n.map(|x| x + 1) };
        let wand = |i: usize| -> Vec<usize> {
            let mut k: Vec<usize> = an[i].iter().flat_map(|z| v.iter().map(|e| erster(*z) + e)).collect();
            k.sort_unstable();
            k.dedup();
            let d: Vec<f32> = k.iter().map(|k| raum.lager(i, mitte_von(&rk, *k)).abs()).collect();
            let min = d.iter().copied().fold(f32::MAX, f32::min);
            k.into_iter().zip(d).filter(|x| x.1 < min + 0.6 * h).map(|x| x.0).collect()
        };
        let mut fest = vec![false; anzahl];
        self.fest.iter().for_each(|i| wand(*i).into_iter().for_each(|k| fest[k] = true));
        let mut lasten = Vec::new();
        for (wo, kraft) in &self.lasten {
            let k: Vec<usize> = wo.iter().flat_map(|i| wand(*i)).filter(|k| !fest[*k]).collect();
            if k.is_empty() {
                return Err(tx!("Ein Lager mit Kraft sitzt direkt auf einem festen Lager. Bitte weiter auseinander setzen.", "A loaded bearing sits right on a fixed one. Please move them apart."));
            }
            let mut f: U = vec![[0.0; 3]; anzahl];
            k.iter().for_each(|i| (0..3).for_each(|a| f[*i][a] += kraft[a] / k.len() as f32));
            lasten.push(f);
        }
        let mut stehen: Vec<bool> = aktiv.iter().map(|i| raum.muss(mitte_von(&r, *i as usize)) < 0.0).collect();
        for i in an.iter().flatten() {
            if let Ok(z) = aktiv.binary_search(&(*i as u32)) {
                stehen[z] = true;
            }
        }
        Ok(Stufe { g: Gitternetz { r, aktiv, knoten, stehen }, fest, lasten, an })
    }

    /// Rechenwürfel für den ganzen Block, so dass ungefähr `elemente` frei sind.
    fn grob(&self, raum: &Raum, elemente: f32) -> Result<Stufe, String> {
        let d = sub(raum.kasten.1, raum.kasten.0);
        let block = d[0] * d[1] * d[2];
        let mut h = (block / elemente).cbrt();
        let probe = Raster::um(raum.kasten, (block / 30_000.0).cbrt());
        let (mut alle, mut frei) = (0.0f32, 0.0f32);
        for i in 0..probe.anzahl() {
            let p = mitte_von(&probe, i);
            if (0..3).all(|k| p[k] > raum.kasten.0[k] && p[k] < raum.kasten.1[k]) {
                alle += 1.0;
                frei += f32::from(u8::from(raum.hart(p) < 0.0));
            }
        }
        h *= (frei / alle.max(1.0)).clamp(0.2, 1.0).cbrt();
        self.stufe(raum, raum.kasten, h, |_| true)
    }

    pub fn bauen(&self, melden: impl Fn(f32, &str)) -> Result<Form, String> {
        melden(0.03, &tx!("Platz rund um die Lager suchen", "Finding the space around the bearings"));
        self.gleich_pruefen()?;
        let grobe = (0.6 * self.elemente as f32).min(36_000.0);
        let mut raum = self.raum(false);
        let mut augen = self.augen_volumen(&raum)?;
        let a = match self.grob(&raum, grobe) {
            // Kein Weg im kleinen Block: das Hindernis ganz umgehen
            Err(e) if e.is_empty() => {
                raum = self.raum(true);
                augen = self.augen_volumen(&raum)?;
                self.grob(&raum, grobe).map_err(|e| if e.is_empty() {
                    tx!("Zwischen den Lagern gibt es keinen freien Weg. Das Hindernis oder der Abstand dazu versperrt alles, vielleicht hilft auch „Bohrungen zugänglich halten“ auszuschalten.", "There is no free path between the bearings. The obstacle or its clearance blocks everything; turning off “Keep bores accessible” may help too.")
                } else { e })?
            }
            x => x?,
        };
        let n = a.g.r.n;
        let mut frei = vec![false; a.g.r.anzahl()];
        a.g.aktiv.iter().for_each(|i| frei[*i as usize] = true);

        // Wie viel Material? Länge des kürzesten Netzes zwischen den Lagern mal Querschnitt
        let auge: f32 = augen.iter().sum();
        let eins: Vec<f32> = frei.iter().map(|f| f32::from(u8::from(*f))).collect();
        let mut drin = vec![false; self.lager.len()];
        let mut nah = vec![f32::MAX; self.lager.len()];
        nah[0] = 0.0;
        let (mut lang, mut quadrate) = (0.0, 0.0f32);
        while let Some(i) = (0..drin.len()).filter(|i| !drin[*i]).min_by(|x, y| nah[*x].total_cmp(&nah[*y])) {
            drin[i] = true;
            lang += nah[i];
            quadrate += (nah[i] * a.g.r.h).powi(2);
            let d = wege(n, &eins, &a.an[i]).0;
            (0..nah.len()).for_each(|j| nah[j] = a.an[j].iter().map(|k| d[*k]).fold(nah[j], f32::min));
        }
        let lang = lang.max(1.0) * a.g.r.h;
        let streben = match self.menge {
            Menge::Volumen(v) if v < 1.25 * auge => {
                return Err(tx!("Allein die Ringe um die Lager wiegen schon {:.0} % davon. Mehr Gewicht erlauben oder den Rand dünner machen.", "The rings around the bearings alone already take {:.0} % of that. Allow more weight or make the rim thinner.", 100.0 * auge / v));
            }
            Menge::Volumen(v) => v - auge,
            // Je länger eine Verbindung, desto dicker muss sie sein. Nur nach der Strebendicke
            // würden kleine Teile zum Klumpen und große zu dürr.
            Menge::Streben(z) => (z * 1.12 * self.dicke.sqrt() * quadrate).max(2.0 * 0.785 * self.dicke * self.dicke * lang),
        };
        // Die groben Würfel können dünne Streben nicht abbilden: dort mehr Material erlauben
        let grob_streben = streben.max(14.0 * a.g.r.h * a.g.r.h * lang);

        // Grob im ganzen Block
        let f = Formauftrag {
            fest: Vec::new(), lasten: Vec::new(), halten: Vec::new(), filter: 0.7, rand: self.rand, anteil: 0.0, dicke: self.dicke,
            gleich: self.gleich, elemente: 0, runden: (self.runden * 2 / 5).max(12), e_modul: self.e_modul,
            // Der Block ist fast leer: mit etwas mehr Rest darin bleibt das Gleichungssystem gutmütig
            leer: (1e-2, 3e-3), zuviel: 1.0, exponent: (1.0, 3.0), schritte: 50, scharf: 1.0, rest: (3e-2, 2e-2),
        };
        let start = |g: &Gitternetz, x: &dyn Fn(V) -> f32| -> Vec<f32> {
            g.aktiv.iter().zip(&g.stehen).map(|(i, s)| if *s { 1.0 } else { x(mitte_von(&g.r, *i as usize)).clamp(0.02, 1.0) }).collect()
        };
        let ziel = |g: &Gitternetz, stufen: f32| {
            let steht = g.stehen.iter().filter(|s| **s).count() as f32;
            // Etwas Luft muss bleiben, sonst gibt es nichts zu verteilen
            steht + (stufen / g.r.h.powi(3)).clamp(8.0, 0.85 * (g.aktiv.len() as f32 - steht).max(10.0))
        };
        let mut loeser = Loeser::neu(n, &a.g.knoten, a.fest.clone());
        let mut u: Vec<U> = a.lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        let gleich = grob_streben / (a.g.aktiv.len() as f32 * a.g.r.h.powi(3));
        let grob = f.optimieren(&a.g, &mut loeser, &a.lasten, &mut u, start(&a.g, &|_| gleich), ziel(&a.g, grob_streben), &|t, was| melden(0.06 + 0.22 * t, was))?;
        let mut cg = grob.cg;
        drop((loeser, u));

        // Hängt ein Lager in der Luft, bekommt es einen eigenen Steg auf dem kürzesten Weg
        let mut dichte = vec![0.0f32; a.g.r.anzahl()];
        a.g.aktiv.iter().zip(&grob.dichte).for_each(|(i, d)| dichte[*i as usize] = *d);
        let stoff: Vec<bool> = dichte.iter().map(|d| *d > 0.12).collect();
        // Hier nur als Korridor, damit der feine Bereich alle Lager erreicht. Echte Stege kommen
        // erst ganz am Ende dazu, sonst nähmen sie den Streben die Kraft weg.
        self.anbinden(&mut raum, &a, &stoff, &dichte);
        let korridor = std::mem::take(&mut raum.stege);
        let im_korridor = |p: V| korridor.iter().any(|s| strecke(p, s.0, s.1) < 0.6 * self.dicke + a.g.r.h);

        // Fein nur noch in der Nähe dessen, was die grobe Rechnung behalten hat
        let weit = (1.2 * self.dicke / a.g.r.h).max(1.7);
        let mut nah = dichte.clone();
        zelt(&mut nah, n, weit);
        let mut sortiert: Vec<f32> = (0..nah.len()).filter(|i| frei[*i]).map(|i| nah[i]).collect();
        sortiert.sort_unstable_by(|x, y| y.total_cmp(x));
        // So eng wie möglich, aber alle Lager müssen darin noch verbunden sein
        let mut breit = (6.0 * streben + 2.0 * auge) / a.g.r.h.powi(3) + 300.0;
        let schwelle = loop {
            let w = sortiert[(breit as usize).min(sortiert.len() - 1)];
            let drin: Vec<bool> = (0..nah.len()).map(|i| frei[i] && (nah[i] >= w || im_korridor(mitte_von(&a.g.r, i)) || raum.muss(mitte_von(&a.g.r, i)) < 0.5 * a.g.r.h)).collect();
            let f = fluten(n, &drin, a.an[0].iter().copied());
            if breit as usize >= sortiert.len() || a.an.iter().all(|a| a.iter().any(|k| f[*k])) {
                break w;
            }
            breit *= 1.3;
        };
        let band = |p: V| weich(&a.g.r, &nah, p) > schwelle || im_korridor(p) || raum.muss(p) < a.g.r.h;
        let (mut lo, mut hi, mut zahl) = ([f32::MAX; 3], [f32::MIN; 3], 0usize);
        for i in 0..a.g.r.anzahl() {
            let p = mitte_von(&a.g.r, i);
            if frei[i] && band(p) || raum.muss(p) < 0.0 {
                zahl += 1;
                (0..3).for_each(|k| { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); });
            }
        }
        for l in &self.lager {
            let k = l.netz.kasten();
            (0..3).for_each(|x| { lo[x] = lo[x].min(k.0[x] - self.rand); hi[x] = hi[x].max(k.1[x] + self.rand); });
        }
        for k in (0..3).filter(|k| self.gleich[*k]) {
            let w = (hi[k] - raum.mitte[k]).max(raum.mitte[k] - lo[k]);
            (lo[k], hi[k]) = (raum.mitte[k] - w, raum.mitte[k] + w);
        }
        let kasten = ([0, 1, 2].map(|k| (lo[k] - a.g.r.h).max(raum.kasten.0[k])), [0, 1, 2].map(|k| (hi[k] + a.g.r.h).min(raum.kasten.1[k])));
        let d = sub(kasten.1, kasten.0);
        let h = (zahl as f32 * a.g.r.h.powi(3) / self.elemente as f32).cbrt()
            .max((d[0] * d[1] * d[2] / 700_000.0).cbrt()).max(self.dicke / 6.0).min(a.g.r.h);
        let mut b = self.stufe(&raum, kasten, h, band).map_err(|e| if e.is_empty() { tx!("Die Streben sind für diese Rechnung zu dünn. Dickere Streben oder mehr Genauigkeit wählen.", "The struts are too thin for this calculation. Choose thicker struts or a finer accuracy.") } else { e })?;
        let f = Formauftrag { runden: self.runden, exponent: (2.0, 3.0), schritte: 80, scharf: 8.0, zuviel: 0.0, leer: (1e-2, 1e-3), rest: (2e-2, 8e-3), ..f };
        let mut loeser = Loeser::neu(b.g.r.n, &b.g.knoten, b.fest.clone());
        let mut u: Vec<U> = b.lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        let vorher = start(&b.g, &|p| weich(&a.g.r, &dichte, p));
        let mut fein = f.optimieren(&b.g, &mut loeser, &b.lasten, &mut u, vorher, ziel(&b.g, streben), &|t, was| melden(0.3 + 0.4 * t, was))?;
        cg += fein.cg;
        let voll_steif = fein.voll;
        let mut feld;
        let mut durchgang = 0;
        let f = Formauftrag { runden: self.runden / 3, exponent: (3.0, 3.0), leer: (1e-3, 1e-3), schritte: 50, zuviel: 0.0, ..f };
        loop {
            // Inseln ohne Lager tragen nichts, ihr Material kommt den Streben zugute
            feld = std::mem::take(&mut fein.feld);
            let mut dicht = vec![false; b.g.r.anzahl()];
            b.g.aktiv.iter().zip(&b.g.stehen).for_each(|(i, s)| dicht[*i as usize] = *s || feld[*i as usize] > 0.25);
            let dran = fluten(b.g.r.n, &dicht, b.an.iter().flatten().copied());
            for z in (0..dicht.len()).filter(|z| dicht[*z] && !dran[*z]) {
                feld[z] = 0.0;
            }
            let k = ((0.6 * self.dicke / b.g.r.h).round() as usize).clamp(2, 4);
            // Als Verbindung zählt nur, was dick genug ist: Engstellen fallen beim Aussieben weg
            let mut stoff = vec![false; b.g.r.anzahl()];
            b.g.aktiv.iter().zip(&b.g.stehen).for_each(|(i, s)| stoff[*i as usize] = *s || feld[*i as usize] > 0.6);
            stoff = sieben(b.g.r.n, &stoff, k);
            b.g.aktiv.iter().zip(&b.g.stehen).for_each(|(i, s)| stoff[*i as usize] |= *s);
            // Wo eine Strebe unter die Mindestdicke gerutscht und abgerissen ist, kommt ein Steg
            // hinein. Danach verteilt sich das übrige Material noch einmal neu darum herum.
            let neu = self.anbinden(&mut raum, &b, &stoff, &feld);
            for (i, s) in b.g.aktiv.iter().zip(&mut b.g.stehen) {
                *s |= raum.muss(mitte_von(&b.g.r, *i as usize)) < 0.0;
            }
            if !neu || durchgang == 2 {
                break;
            }
            let vorher = b.g.stehen.iter().zip(&fein.dichte).map(|(s, d)| if *s { 1.0 } else { d.clamp(0.02, 1.0) }).collect();
            let von = 0.7 + 0.08 * durchgang as f32;
            fein = f.optimieren(&b.g, &mut loeser, &b.lasten, &mut u, vorher, ziel(&b.g, streben), &|t, was| melden(von + 0.08 * t, was))?;
            cg += fein.cg;
            durchgang += 1;
        }

        melden(0.86, &tx!("Glatte Form erzeugen", "Building the smooth shape"));
        // Das Glätten darf die Luft zum Hindernis nicht aufbrauchen
        raum.luft += 0.1 * b.g.r.h;
        let (netz, lose, grenze) = self.haut(&raum, &b.g.r, &feld, streben)?;
        melden(0.93, &tx!("Fertige Form nachrechnen", "Checking the finished shape"));
        let da: Vec<bool> = b.g.aktiv.iter().zip(&b.g.stehen)
            .map(|(i, s)| *s || weich(&b.g.r, &feld, mitte_von(&b.g.r, *i as usize)) > grenze).collect();
        // Diese Zahlen sieht man am Ende, dafür darf der Löser länger arbeiten
        let werte = Formauftrag { schritte: 600, ..f }.nachrechnen(&b.g, &mut loeser, &b.lasten, &mut u, &da, &mut cg);
        Ok(Form { netz, lose, schritt: b.g.r.h, werte, voll: voll_steif, cg })
    }

    /// Lager, die nicht mit der Last zusammenhängen, bekommen einen Steg auf dem kürzesten Weg.
    fn anbinden(&self, raum: &mut Raum, s: &Stufe, stoff: &[bool], feld: &[f32]) -> bool {
        let n = s.g.r.n;
        // Vorhandene Streben sind billig, der Weg folgt ihnen also bis zur Lücke. Dicht am
        // Hindernis ist es teurer: dort würde der Steg angeschnitten
        let mut kosten = vec![0.0f32; s.g.r.anzahl()];
        for i in &s.g.aktiv {
            let d = feld[*i as usize].clamp(0.0, 1.0);
            let eng = d < 0.3 && raum.hart(mitte_von(&s.g.r, *i as usize)) > -0.75 * self.dicke;
            kosten[*i as usize] = if eng { 5.0 } else { 1.0 } / (0.05 + d);
        }
        let mut fertig = fluten(n, stoff, s.an[self.lasten[0].0[0]].iter().copied());
        let mut neu = false;
        for (i, an) in s.an.iter().enumerate() {
            if an.iter().any(|k| fertig[*k]) {
                continue;
            }
            neu = true;
            let alle: Vec<usize> = (0..fertig.len()).filter(|k| fertig[*k]).collect();
            let (d, von) = wege(n, &kosten, &alle);
            let Some(mut k) = an.iter().copied().min_by(|x, y| d[*x].total_cmp(&d[*y])) else { continue };
            let mut weg = vec![mitte_von(&s.g.r, k)];
            let mut duenn = vec![!stoff[k]];
            let ziel = i;
            while von[k] != u32::MAX {
                k = von[k] as usize;
                weg.push(mitte_von(&s.g.r, k));
                duenn.push(!stoff[k]);
            }
            // Glatt ziehen, aber nicht in ein Hindernis hinein
            for _ in 0..200 {
                for j in 1..weg.len().max(2) - 1 {
                    let m = [0, 1, 2].map(|x| 0.5 * weg[j][x] + 0.25 * (weg[j - 1][x] + weg[j + 1][x]));
                    let da = raum.hart(m);
                    if da < -0.65 * self.dicke || da <= raum.hart(weg[j]) {
                        weg[j] = m;
                    }
                }
            }
            // Beide Enden bis ins Auge des nächsten Lagers verlängern, sonst bleibt ein Spalt
            let (a, b) = (weg[0], weg[weg.len() - 1]);
            weg.insert(0, raum.ins_auge(ziel, a));
            duenn.insert(0, duenn[0]);
            if let Some(j) = (0..s.an.len()).filter(|j| *j != ziel).min_by(|x, y| raum.auge(*x, b).total_cmp(&raum.auge(*y, b))).filter(|j| raum.auge(*j, b) < 2.0 * s.g.r.h) {
                weg.push(raum.ins_auge(j, b));
                duenn.push(duenn[duenn.len() - 1]);
            }
            // Nur die Lücken schließen, mit etwas Überlappung in die Streben hinein
            let nah = |j: usize| duenn[j.saturating_sub(4)..(j + 4).min(duenn.len())].iter().any(|x| *x);
            let neue: Vec<(V, V)> = weg.windows(2).enumerate().filter(|(j, _)| nah(*j)).map(|(_, w)| (w[0], w[1])).collect();
            for (a, b) in neue {
                let paare: Vec<(V, V)> = raum.bilder(a).zip(raum.bilder(b)).collect();
                raum.stege.extend(paare.into_iter().map(|(a, b)| (a, b, 0.5 * self.dicke)));
            }
            for (z, m) in fluten(n, stoff, an.iter().copied()).into_iter().enumerate() {
                fertig[z] |= m;
            }
            an.iter().for_each(|k| fertig[*k] = true);
        }
        neu
    }

    fn haut(&self, raum: &Raum, rg: &Raster, feld: &[f32], streben: f32) -> Result<(Netz, usize, f32), String> {
        let kasten = (rg.o.map(|x| x - 0.5 * rg.h), [0, 1, 2].map(|k| rg.o[k] + (rg.n[k] as f32 - 0.5) * rg.h));
        // Fein genug für die dünnste Wand, auch wenn grob gerechnet wurde: sonst reißen die Ringe auf
        let mut h = (0.5 * rg.h).min(0.4 * self.rand).min(0.4 * self.dicke).max(0.15 * rg.h);
        while Raster::um(kasten, h).anzahl() > 4_500_000 {
            h *= 1.05;
        }
        let rf = Raster::um(kasten, h);
        let ort = |i: usize| mitte_von(&rf, i);
        // Ein Hauch neben null: Rasterpunkte genau auf einer Grenzfläche machen Nadeln
        let hart: Vec<f32> = (0..rf.anzahl()).map(|i| raum.hart(ort(i))).collect();
        // Dichte, ab der es Material ist: so gewählt, dass das gewünschte Volumen herauskommt
        let mut werte: Vec<f32> = (0..hart.len()).filter(|i| hart[*i] < 0.0).filter_map(|i| {
            let p = ort(i);
            let w = weich(rg, feld, p);
            (w > 0.02 && raum.augen(p) > 0.0).then_some(w)
        }).collect();
        if werte.is_empty() {
            return Err(tx!("Es bleibt kein Material übrig. Bitte mehr Material erlauben.", "No material is left. Please allow more material."));
        }
        let platz = ((streben / h.powi(3)) as usize).min(werte.len() - 1);
        let grenze = werte.select_nth_unstable_by(platz, |a, b| b.total_cmp(a)).1.clamp(0.1, 0.7);
        drop(werte);
        // Erst den Freiraum aus der Form schneiden, dann das Ganze weichzeichnen: so enden die
        // Ränder rund, statt messerdünn auszulaufen. Danach kommen die Augen genau hinein.
        let weit = 2.0 * rg.h;
        let mut rund: Vec<f32> = (0..rf.anzahl()).map(|i| {
            let p = ort(i);
            ((grenze - weich(rg, feld, p)) * 3.0 * rg.h).max(raum.frei(p)).clamp(-weit, weit)
        }).collect();
        weichzeichnen(rf.n, &mut rund, (0.7 * rg.h).min(0.2 * self.dicke) / h);
        let stoff = |p: V| {
            let (a, b, k) = (weich(&rf, &rund, p), raum.muss(p), rg.h);
            let q = (k - (a - b).abs()).max(0.0);
            (a.min(b) - q * q / (4.0 * k)).max(raum.frei(p))
        };
        let lage = rf.n[0] * rf.n[1];
        let genau = Kanten { raum, stoff: &stoff, h };
        let mut netz = rf.oberflaeche(|k, s| {
            for (z, w) in s.iter_mut().enumerate() {
                let t = hart[z + k * lage];
                *w = if t > 1.8 * h { t } else { t.max(stoff(ort(z + k * lage))) };
            }
        }, DREIECKE, Some(&genau as &dyn Genau)).ok_or(tx!("Die Form ist zu fein geworden. Bitte gröber rechnen.", "The shape became too fine. Please use a coarser accuracy."))?;
        // Behalten wird, was zu einem Lager gehört (samt Hohlräumen darin)
        let zahl = std::cell::Cell::new(0);
        netz.schalen_filtern(|s| {
            let in_kasten = |s: &(f64, V, V), p: V| (0..3).all(|a| s.1[a] <= p[a] && p[a] <= s.2[a]);
            let ja: Vec<bool> = s.iter().map(|s| s.0 > 0.0 && self.lager.iter().any(|l| {
                let k = l.netz.kasten();
                in_kasten(s, [0, 1, 2].map(|a| 0.5 * (k.0[a] + k.1[a])))
            })).collect();
            zahl.set(ja.iter().filter(|x| **x).count());
            s.iter().zip(&ja).map(|(x, j)| *j || x.0 < 0.0 && s.iter().zip(&ja).any(|(y, k)| *k && in_kasten(y, x.1) && in_kasten(y, x.2))).collect()
        });
        let lose = zahl.get().max(1) - 1;
        genau.verteilen(&mut netz);
        if netz.d.is_empty() {
            return Err(tx!("Es bleibt kein Material übrig. Bitte mehr Material erlauben.", "No material is left. Please allow more material."));
        }
        Ok((netz, lose, grenze))
    }
}

/// Glättet ein Feld wie eine Gaußglocke der Breite `sigma` (in Rasterschritten): dreimal der
/// laufende Mittelwert in jeder Richtung.
fn weichzeichnen(n: [usize; 3], f: &mut [f32], sigma: f32) {
    // Halbe Fensterbreite; der äußerste Wert zählt nur anteilig, damit jede Breite geht
    let r = 0.5 * ((4.0 * sigma * sigma + 1.0).sqrt() - 1.0);
    let (ganz, teil) = (r as usize, r.fract());
    let schritt = [1, n[0], n[0] * n[1]];
    let mut zeile = Vec::new();
    for a in 0..3 {
        let (b, c) = ((a + 1) % 3, (a + 2) % 3);
        for i in 0..n[b] * n[c] {
            let start = i % n[b] * schritt[b] + i / n[b] * schritt[c];
            for _ in 0..3 {
                zeile.clear();
                zeile.extend((0..n[a]).map(|k| f[start + k * schritt[a]]));
                let an = |k: isize| zeile[k.clamp(0, n[a] as isize - 1) as usize];
                for k in 0..n[a] {
                    let (k0, g) = (k as isize, ganz as isize);
                    let innen: f32 = (-g..=g).map(|d| an(k0 + d)).sum();
                    f[start + k * schritt[a]] = (innen + teil * (an(k0 - g - 1) + an(k0 + g + 1))) / (1.0 + 2.0 * r);
                }
            }
        }
    }
}

/// Bohrungen, Stirnflächen und der Abstand zum Hindernis sind Formeln, keine Rasterwerte:
/// damit werden Löcher genau rund und Kanten scharf.
struct Kanten<'a> {
    raum: &'a Raum<'a>,
    stoff: &'a dyn Fn(V) -> f32,
    h: f32,
}

impl Kanten<'_> {
    /// Verteilt die Netzpunkte gleichmäßig und setzt sie dabei immer wieder genau auf die Form.
    /// Bloßes Glätten des Netzes lässt schmale Ränder flattern. Bohrungen, Stirnflächen und
    /// ihre scharfen Kanten bleiben, wo sie sind.
    fn verteilen(&self, netz: &mut Netz) {
        let form = |p: V| self.raum.hart(p).max((self.stoff)(p));
        let eng = 0.03 * self.h;
        let fest: Vec<bool> = netz.p.iter().map(|p| self.raum.genau(*p).abs() < eng || (0..self.raum.a.lager.len()).any(|i| {
            self.raum.auge(i, *p).abs() < eng && self.raum.a.lager[i].rund.as_ref().is_none_or(|z| (z.lage(*p).1 - z.l).abs() < eng)
        })).collect();
        for lauf in 0..8 {
            if lauf % 2 == 0 {
                self.umlegen(netz, &form);
            }
            let mut s = vec![([0.0f32; 3], 0.0f32); netz.p.len()];
            for t in &netz.d {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, netz.p[t[(k + 1) % 3] as usize]);
                    (0..3).for_each(|i| s[a].0[i] += b[i]);
                    s[a].1 += 1.0;
                }
            }
            for (i, (m, n)) in s.iter().enumerate().filter(|(i, s)| !fest[*i] && s.1 > 0.0) {
                let alt = netz.p[i];
                let mut p = [0, 1, 2].map(|k| 0.5 * (alt[k] + m[k] / n));
                for _ in 0..3 {
                    let e = 0.1 * self.h;
                    let g = [0, 1, 2].map(|k| { let (mut a, mut b) = (p, p); a[k] += e; b[k] -= e; (form(a) - form(b)) / (2.0 * e) });
                    let w = (form(p) / dot(g, g).max(0.05)).clamp(-0.3 * self.h, 0.3 * self.h);
                    (0..3).for_each(|k| p[k] -= w * g[k]);
                }
                // Findet der Punkt nicht zurück, bleibt er lieber, wo er war
                if form(p).abs() < 0.05 * self.h {
                    netz.p[i] = p;
                }
            }
        }
        self.umlegen(netz, &form);
    }

    /// Je zwei Dreiecke bilden ein Viereck: nimmt die Diagonale, die näher an der Form liegt.
    /// Sonst stehen an schmalen Rändern Zähnchen quer zur Kante. Auf glatten Flächen zählt,
    /// welche Diagonale die schöneren Dreiecke gibt.
    fn umlegen(&self, netz: &mut Netz, form: &dyn Fn(V) -> f32) {
        let paar = |a: u32, b: u32| (a.min(b), a.max(b));
        let mut an: HashMap<(u32, u32), [usize; 2]> = HashMap::with_capacity(netz.d.len() * 3 / 2);
        for (i, t) in netz.d.iter().enumerate() {
            for k in 0..3 {
                an.entry(paar(t[k], t[(k + 1) % 3])).and_modify(|x| x[1] = i).or_insert([i, usize::MAX]);
            }
        }
        let mut kanten: Vec<_> = an.iter().map(|(k, v)| (*k, *v)).collect();
        kanten.sort_unstable();
        let mut belegt: HashSet<(u32, u32)> = an.into_keys().collect();
        let mut dran = vec![false; netz.d.len()];
        for (e, [i, j]) in kanten {
            if j == usize::MAX || dran[i] || dran[j] {
                continue;
            }
            // Dreieck i läuft a → b → c, Dreieck j läuft b → a → d
            let t = netz.d[i];
            let Some(k) = (0..3).find(|k| paar(t[*k], t[(k + 1) % 3]) == e) else { continue };
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let Some(d) = netz.d[j].into_iter().find(|x| *x != a && *x != b) else { continue };
            if c == d || belegt.contains(&paar(c, d)) {
                continue;
            }
            let [pa, pb, pc, pd] = [a, b, c, d].map(|x| netz.p[x as usize]);
            let flaeche = |x: V, y: V, z: V| kreuz(sub(y, x), sub(z, x));
            let (alt, neu) = ([flaeche(pa, pb, pc), flaeche(pb, pa, pd)], [flaeche(pc, pd, pb), flaeche(pd, pc, pa)]);
            let l2 = |x: V, y: V| { let w = sub(x, y); dot(w, w) };
            // Güte: Fläche zu längster Seite, 0 = Nadel
            let guete = |n: V, x: V, y: V, z: V| dot(n, n).sqrt() / l2(x, y).max(l2(y, z)).max(l2(z, x)).max(1e-12);
            let (ga, gn) = (guete(alt[0], pa, pb, pc).min(guete(alt[1], pb, pa, pd)), guete(neu[0], pc, pd, pb).min(guete(neu[1], pd, pc, pa)));
            // Kein neues Dreieck darf umklappen oder zur Nadel werden
            let summe = [0, 1, 2].map(|k| alt[0][k] + alt[1][k]);
            if neu.iter().any(|n| dot(*n, summe) <= 0.0) || gn < 0.05 {
                continue;
            }
            let fehler = |x: V, y: V| [0.25, 0.5, 0.75].into_iter().map(|s| form([0, 1, 2].map(|k| x[k] + s * (y[k] - x[k]))).abs()).fold(0.0, f32::max);
            let (fa, fneu) = (fehler(pa, pb), fehler(pc, pd));
            let spiel = 0.02 * self.h;
            if fneu < fa - spiel || fneu < fa + 0.25 * spiel && gn > 1.1 * ga {
                (netz.d[i], netz.d[j]) = ([c, d, b], [d, c, a]);
                (dran[i], dran[j]) = (true, true);
                belegt.remove(&e);
                belegt.insert(paar(c, d));
            }
        }
    }

    fn steigung(&self, f: &dyn Fn(V) -> f32, p: V) -> V {
        let e = 0.04 * self.h;
        let g = [0, 1, 2].map(|k| {
            let (mut a, mut b) = (p, p);
            a[k] += e;
            b[k] -= e;
            f(a) - f(b)
        });
        let l = dot(g, g).sqrt().max(1e-12);
        g.map(|x| x / l)
    }
}

impl Genau for Kanten<'_> {
    fn hinein(&self, _: usize, mut p: V) -> Option<V> {
        let start = p;
        for _ in 0..6 {
            let d = self.raum.hart(p);
            if d <= 0.005 {
                let w = sub(p, start);
                return (dot(w, w) < (0.2 * self.h).powi(2)).then_some(p);
            }
            let n = self.steigung(&|p| self.raum.hart(p), p);
            p = [0, 1, 2].map(|k| p[k] - d * n[k]);
        }
        None
    }

    fn stelle(&self, _: (usize, usize), ort: (V, V), a_drin: bool) -> Stelle {
        let auf = |s: f32| [0, 1, 2].map(|k| ort.0[k] + (ort.1[k] - ort.0[k]) * s);
        let (mut u, mut o) = (0.0, 1.0);
        for _ in 0..12 {
            let m = 0.5 * (u + o);
            let p = auf(m);
            if (self.raum.hart(p).max((self.stoff)(p)) < 0.0) == a_drin { u = m } else { o = m }
        }
        let p = auf((0.5 * (u + o)).clamp(0.01, 0.99));
        let g = self.raum.genau(p);
        let nah = g + 0.02 * self.h;
        let teil = nah >= (self.stoff)(p) && nah >= self.raum.hart(p);
        let n = if teil { self.steigung(&|p| self.raum.genau(p), p) } else { self.steigung(&|p| self.raum.hart(p).max((self.stoff)(p)), p) };
        Stelle { p, n, teil }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kern::tests::quader;

    fn bolzen(name: &str, m: V, a: V, l: f32, r: f32) -> Lager {
        // Netz nur für Kasten und Name; die Form steht in `rund`
        let w = [0, 1, 2].map(|k| a[k].abs() * l + (1.0 - a[k] * a[k]).max(0.0).sqrt() * r);
        Lager { name: name.into(), netz: quader([0, 1, 2].map(|k| m[k] - w[k]), [0, 1, 2].map(|k| m[k] + w[k])), rund: Some(Zylinder { m, a, l, r }) }
    }

    /// Schwinge: zwei Lager am Rahmen, eins am Rad, das Rad (Scheibe) ist im Weg.
    fn schwinge() -> Auftrag {
        let y = [0.0, 1.0, 0.0];
        let mut rad = Netz::default();
        let n = 96u32;
        for i in 0..n {
            let w = i as f32 / n as f32 * std::f32::consts::TAU;
            rad.p.extend([[120.0 * w.cos(), -25.0, 120.0 * w.sin()], [120.0 * w.cos(), 25.0, 120.0 * w.sin()]]);
        }
        rad.p.extend([[0.0, -25.0, 0.0], [0.0, 25.0, 0.0]]);
        for i in 0..n {
            let (a, b, j) = (2 * i, 2 * i + 1, (i + 1) % n);
            rad.d.extend([[a, 2 * j, b], [b, 2 * j, 2 * j + 1], [2 * n, 2 * j, a], [2 * n + 1, b, 2 * j + 1]]);
        }
        if rad.volumen() < 0.0 { rad.umdrehen(); }
        assert!(rad.geschlossen());
        Auftrag {
            lager: vec![bolzen("L1", [-190.0, -42.5, 0.0], y, 12.5, 10.0), bolzen("L2", [-190.0, 42.5, 0.0], y, 12.5, 10.0), bolzen("L3", [0.0, -42.5, 0.0], y, 12.5, 15.0)],
            fest: vec![0, 1], lasten: vec![(vec![2], [0.0, 0.0, 500.0]), (vec![2], [0.0, 150.0, 0.0])], hindernisse: vec![rad], abstand: 4.0, rand: 5.0, dicke: 8.0,
            menge: Menge::Streben(1.0), zugang: true, eben: true, gleich: [false; 3], platz: 0.0, elemente: 18_000, runden: 30, e_modul: 2800.0,
        }
    }

    fn stl(netz: &Netz, was: &str) {
        if let Ok(z) = std::env::var("GW_STL") {
            let mut b = vec![0u8; 80];
            b.extend((netz.d.len() as u32).to_le_bytes());
            for i in 0..netz.d.len() {
                netz.normale(i).iter().chain(netz.ecken(i).iter().flatten()).for_each(|x| b.extend(x.to_le_bytes()));
                b.extend([0, 0]);
            }
            std::fs::write(format!("{z}_{was}.stl"), b).unwrap();
        }
    }

    /// GW_N=40000 GW_RUNDEN=36 rechnet die Fälle so genau wie im Plugin
    fn pruefen(a: Auftrag, was: &str) -> Form {
        let von = |n: &str, sonst: usize| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst);
        let d = von("GW_DICKE", 0);
        let a = if d > 0 { Auftrag { dicke: d as f32, rand: 4.0, abstand: 3.0, menge: Menge::Streben(von("GW_MENGE", 100) as f32 / 100.0), ..a } } else { a };
        let a = &Auftrag { elemente: von("GW_N", a.elemente), runden: von("GW_RUNDEN", a.runden), ..a };
        let t = std::time::Instant::now();
        let f = a.bauen(|_, _| ()).unwrap();
        println!("{was}: {:?}, {:.1} cm3, {} Dreiecke, Wuerfel {:.2}, cg {}, lose {}, dicht {}, {:?}", t.elapsed(), f.netz.volumen() / 1000.0, f.netz.d.len(), f.schritt, f.cg, f.lose, f.netz.geschlossen(), f.werte);
        stl(&f.netz, was);
        assert!(f.netz.geschlossen() && f.lose == 0);
        // Nichts im Hindernis, nichts in den Bohrungen, jede Bohrung hat ihre Wand
        let raum = a.raum(true);
        for p in &f.netz.p {
            if let Some(w) = &raum.weg { assert!(w.lesen(*p) > a.abstand - 0.15, "{p:?} {}", w.lesen(*p)); }
        }
        for (i, l) in a.lager.iter().enumerate() {
            let z = l.rund.unwrap();
            let tiefste = f.netz.p.iter().map(|p| z.lage(*p)).filter(|x| x.1 < z.l).map(|x| x.0 - z.r).fold(f32::MAX, f32::min);
            assert!(tiefste.abs() < 0.03, "Lager {i}: {tiefste}");
        }
        f
    }

    #[test]
    fn schwinge_am_rad_vorbei() { pruefen(schwinge(), "schwinge"); }

    /// Lager auf beiden Seiten der Scheibe: der kleine Block reicht nicht, es muss außen herum.
    #[test]
    fn um_die_scheibe_herum() {
        let mut a = schwinge();
        a.lager = vec![bolzen("vorn", [-40.0, -42.5, 0.0], [0.0, 1.0, 0.0], 12.5, 10.0), bolzen("hinten", [-40.0, 42.5, 0.0], [0.0, 1.0, 0.0], 12.5, 10.0)];
        a.fest = vec![0];
        a.lasten = vec![(vec![1], [0.0, 0.0, 500.0])];
        a.elemente = 10_000;
        a.runden = 24;
        pruefen(a, "herum");
    }

    /// Ein festes Lager weit weg von der Last bekommt trotzdem Anschluss.
    #[test]
    fn unnoetiges_lager_haengt_nicht_in_der_luft() {
        let mut a = schwinge();
        a.hindernisse.clear();
        a.lager[1] = bolzen("fern", [-420.0, 0.0, 120.0], [0.0, 1.0, 0.0], 12.5, 10.0);
        a.elemente = 9_000;
        a.runden = 20;
        pruefen(a, "fern");
    }

    /// Halterung wie das bekannte Triebwerksteil: vier Füße, zwei Laschen
    #[test]
    fn halterung_mit_symmetrie() {
        let (x, z) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut a = schwinge();
        a.lager = [(20.0, 20.0), (20.0, -20.0), (-20.0, -20.0), (-20.0, 20.0)].iter().map(|p| bolzen("F", [p.0, p.1, 2.5], z, 2.5, 2.5)).collect();
        a.lager.extend([10.0, -10.0].map(|p| bolzen("B", [p, -5.0, 26.0], x, 2.5, 3.0)));
        let von = |n: &str, sonst: f32| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst);
        a = Auftrag { fest: vec![0, 1, 2, 3], lasten: if von("GW_ALLE", 1.0) > 0.0 { vec![(vec![4, 5], [1.7, 0.0, 0.0]), (vec![4, 5], [0.0, 1.7, 0.0]), (vec![4, 5], [0.0, 0.0, 1.7])] } else { vec![(vec![4, 5], [1.0, 1.0, 1.0]), (vec![4, 5], [0.3, 0.0, 0.0])] }, hindernisse: Vec::new(),
            abstand: 3.0, rand: von("GW_RAND", 4.0), dicke: von("GW_D", 4.0), menge: Menge::Streben(von("GW_M", 1.0)), gleich: [true, false, false], elemente: 14_000, runden: 20, ..a };
        a.gleich[1] = true;
        assert!(a.bauen(|_, _| ()).err().unwrap().contains("B"));
        a.gleich[1] = false;
        let f = pruefen(a, "halter");
        let k = f.netz.kasten();
        assert!(k.0[2] > -0.05, "wächst unter die Füße: {}", k.0[2]);
        // Auf beiden Seiten gleich viel
        let m = f.netz.p.iter().map(|p| p[0]).sum::<f32>() / f.netz.p.len() as f32;
        assert!(m.abs() < 0.4 && (k.0[0] + k.1[0]).abs() < 0.4, "schief: {m} {k:?}");
    }

    #[test]
    fn engstellen_zaehlen_nicht() {
        // Zwei Blöcke 3x3x3, verbunden durch einen Hals aus einem Würfel
        let n = [7, 3, 3];
        let voll: Vec<bool> = (0..63).map(|i| i % 7 != 3 || i == 3 + 7 * 4).collect();
        let s = sieben(n, &voll, 2);
        assert!((0..63).all(|i| s[i] == (i % 7 != 3)));
        assert!(!fluten(n, &s, [0].into_iter())[6]);
    }

    #[test]
    fn klare_meldungen() {
        let mut a = schwinge();
        a.menge = Menge::Volumen(5_000.0);
        assert!(a.bauen(|_, _| ()).is_err_and(|e| e.contains("Ringe")));
        let mut a = schwinge();
        a.lager[2] = bolzen("L3", [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 12.5, 15.0);
        assert!(a.bauen(|_, _| ()).is_err_and(|e| e.contains("L3")));
    }
}
