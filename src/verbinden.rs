//! Lager verbinden: generatives Design ohne gezeichneten Bauraum.
//!
//! Gewählt werden nur die Lager (Achsen, Bolzen) und was im Weg ist. Den Block drumherum legt
//! die Rechnung selbst an. Erst wird darin grob gerechnet, dann fein nur noch dort, wo die
//! Streben wirklich laufen; sonst wären die Würfel im großen Block viel zu grob.

use crate::bau::DREIECKE;
use crate::fem::{Loeser, U, ecken};
use crate::farbe::Belastung;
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

#[derive(Clone)]
pub struct Lager {
    pub name: String,
    pub netz: Netz,
    /// `None`: kein Bolzen, dann bleibt rundum Material stehen
    pub rund: Option<Zylinder>,
    /// Nur diese Fläche des Körpers ist gemeint: die Streben enden darauf, drum herum kommt nichts
    pub flaeche: Option<Flaeche>,
}

impl Lager {
    /// Kasten um das, was verbunden wird
    fn kasten(&self) -> (V, V) { self.flaeche.as_ref().map_or_else(|| self.netz.kasten(), |f| f.kasten) }
}

/// Eine angeklickte Fläche: ihre Dreiecke, ihr Umriss und, wenn sie eben ist, Richtung und Lage
#[derive(Clone)]
pub struct Flaeche {
    t: Vec<([V; 3], V)>,
    /// Je Dreieck Mitte und Umkreis: was sicher weiter weg ist, wird übersprungen
    um: Vec<(V, f32)>,
    umriss: Vec<(V, V)>,
    kasten: (V, V),
    eben: Option<(V, f32)>,
    /// Etwa der Radius des größten Kreises, der hineinpasst
    innen: f32,
}

impl Flaeche {
    /// Stoßen die Flächen an einer gemeinsamen Kante glatt aneinander?
    fn naht(&self, g: &Flaeche) -> bool {
        let an = |f: &Flaeche, a: V, b: V| f.t.iter().find(|t| t.0.contains(&a) && t.0.contains(&b)).map(|t| t.1);
        self.umriss.iter().filter(|(a, b)| g.umriss.contains(&(*a, *b)) || g.umriss.contains(&(*b, *a)))
            .any(|(a, b)| matches!((an(self, *a, *b), an(g, *a, *b)), (Some(n), Some(m)) if dot(n, m) > 0.93))
    }

    /// Beide Flächen als eine
    fn mit(&self, g: &Flaeche) -> Flaeche {
        let mut netz = Netz::default();
        let mut nr: HashMap<[u32; 3], u32> = HashMap::new();
        for t in self.t.iter().chain(&g.t) {
            netz.d.push(t.0.map(|p| *nr.entry(p.map(f32::to_bits)).or_insert_with(|| { netz.p.push(p); netz.p.len() as u32 - 1 })));
        }
        Flaeche::neu(&netz, &(0..netz.d.len()).collect::<Vec<_>>())
    }

    pub fn neu(netz: &Netz, wahl: &[usize]) -> Flaeche {
        let t: Vec<([V; 3], V)> = wahl.iter().map(|i| (netz.ecken(*i), netz.normale(*i))).collect();
        let mut kanten: HashMap<(u32, u32), usize> = HashMap::new();
        let mut kasten = ([f32::MAX; 3], [f32::MIN; 3]);
        for i in wahl {
            let d = netz.d[*i];
            for k in 0..3 {
                let (a, b) = (d[k], d[(k + 1) % 3]);
                *kanten.entry((a.min(b), a.max(b))).or_default() += 1;
                let p = netz.p[a as usize];
                (0..3).for_each(|x| { kasten.0[x] = kasten.0[x].min(p[x]); kasten.1[x] = kasten.1[x].max(p[x]) });
            }
        }
        let mut umriss: Vec<_> = kanten.into_iter().filter(|k| k.1 == 1).map(|k| k.0).collect();
        umriss.sort_unstable();
        let umriss: Vec<(V, V)> = umriss.into_iter().map(|(a, b)| (netz.p[a as usize], netz.p[b as usize])).collect();
        let innen = 2.0 * netz.inhalt(wahl) as f32 / umriss.iter().map(|(a, b): &(V, V)| laenge(sub(*b, *a))).sum::<f32>().max(1e-6);
        // Richtung des größten Dreiecks, Nadeln haben keine verlässliche
        let n = wahl.iter().max_by(|a, b| netz.inhalt(&[**a]).total_cmp(&netz.inhalt(&[**b]))).map_or([0.0; 3], |i| netz.normale(*i));
        let lage = t.first().map_or(0.0, |t| dot(n, t.0[0]));
        let eben = t.iter().flat_map(|t| t.0).all(|p| (dot(n, p) - lage).abs() < 0.01).then_some((n, lage));
        let um = t.iter().map(|t| {
            let m = [0, 1, 2].map(|k| (t.0[0][k] + t.0[1][k] + t.0[2][k]) / 3.0);
            (m, t.0.iter().map(|p| laenge(sub(*p, m))).fold(0.0, f32::max))
        }).collect();
        Flaeche { t, um, umriss, kasten, eben, innen }
    }

    fn bis_kasten(&self, p: V) -> f32 {
        let d = [0, 1, 2].map(|k| (self.kasten.0[k] - p[k]).max(p[k] - self.kasten.1[k]).max(0.0));
        dot(d, d).sqrt()
    }

    /// Nächster Punkt der Fläche und ihre Richtung nach außen dort
    fn naechster(&self, p: V) -> (V, V) { self.naechster_aus(p, 0..self.t.len()) }

    fn naechster_aus(&self, p: V, wahl: impl Iterator<Item = usize>) -> (V, V) {
        let mut beste = (f32::MAX, p, [0.0; 3]);
        for i in wahl {
            let (([a, _, _], n), (m, weit)) = (&self.t[i], &self.um[i]);
            let (h, grenze) = (dot(sub(p, *a), *n), beste.0 + weit + 0.01);
            let zur_mitte = sub(p, *m);
            if h.abs() > beste.0 + 0.01 || dot(zur_mitte, zur_mitte) > grenze * grenze { continue }
            let q = self.am_dreieck(p, i);
            let d = laenge(sub(q, p));
            if d < beste.0 { beste = (d, q, *n) }
        }
        (beste.1, beste.2)
    }

    /// Nächster Punkt eines Dreiecks
    fn am_dreieck(&self, p: V, i: usize) -> V {
        let ([a, b, c], n) = &self.t[i];
        let h = dot(sub(p, *a), *n);
        let fuss = [0, 1, 2].map(|k| p[k] - h * n[k]);
        let drin = [(a, b), (b, c), (c, a)].iter().all(|(x, y)| dot(kreuz(sub(**y, **x), sub(fuss, **x)), *n) >= 0.0);
        if drin { return fuss }
        [(a, b), (b, c), (c, a)].iter().map(|(x, y)| auf_strecke(p, **x, **y)).min_by(|x, y| laenge(sub(*x, p)).total_cmp(&laenge(sub(*y, p)))).unwrap_or(p)
    }

    /// Abstand zur Fläche; weit weg nur ungefähr
    fn abstand(&self, p: V, genau_bis: f32) -> f32 {
        let grob = self.bis_kasten(p);
        if grob > genau_bis { grob } else { laenge(sub(self.naechster(p).0, p)) }
    }

    /// Direkt hinter der Fläche, höchstens `tief` im Körper
    fn dahinter(&self, p: V, tief: f32) -> bool {
        if self.bis_kasten(p) > tief { return false }
        let (q, n) = self.naechster(p);
        let d = sub(p, q);
        let l = laenge(d);
        l < tief && -dot(d, n) >= 0.9 * l
    }

    /// Kein Fuß steht über den Rand der Fläche: erst mit dem Abstand zu ihr darf es breiter werden,
    /// 45 Grad schräg (positiv = zu weit draußen). Gilt nur bis zur Höhe `hoch`
    fn ueber(&self, p: V, hoch: f32) -> f32 {
        let Some((n, lage)) = self.eben else { return f32::MIN };
        let z = dot(n, p) - lage;
        let weit = self.bis_kasten(p);
        // Weit genug draußen genügt der ungefähre Wert
        if z < 0.0 || z > hoch { return -(z - hoch).abs().min(hoch) }
        let q = [0, 1, 2].map(|k| p[k] - z * n[k]);
        let seite = if weit > 3.0 * hoch { weit } else {
            let d = laenge(sub(self.naechster(q).0, q));
            if d > 1e-4 { d } else { -self.zum_umriss(q) }
        };
        (seite - z).min(hoch - z)
    }

    /// Abstand zur Fläche, Höhe über ihr (negativ = dahinter) und wie weit seitlich daneben
    /// (negativ = darüber). Geht auch bei gebogenen Flächen
    fn lage(&self, p: V, kacheln: &Kacheln) -> (f32, f32, f32) {
        let (q, n) = match kacheln.bei(p) {
            Some((t, _)) => self.naechster_aus(p, t.iter().map(|i| *i as usize)),
            None => self.naechster(p),
        };
        let d = sub(p, q);
        let z = dot(d, n);
        let rand = match kacheln.bei(q) {
            Some((_, u)) => u.iter().map(|i| { let (a, b) = self.umriss[*i as usize]; strecke(q, a, b) }).fold(f32::MAX, f32::min),
            None => self.zum_umriss(q),
        };
        let seite = if rand > 1e-3 { -rand } else { (dot(d, d) - z * z).max(0.0).sqrt() };
        (laenge(d), z, seite)
    }

    /// Wie weit der Punkt vom Umriss weg ist
    fn zum_umriss(&self, p: V) -> f32 { self.umriss.iter().map(|(a, b)| strecke(p, *a, *b)).fold(f32::MAX, f32::min) }
}

/// Für den Raum um eine Fläche in Kacheln: welche Dreiecke und Randstücke dort überhaupt die
/// nächsten sein können. Das Ergebnis ist dasselbe wie mit allen, nur viel schneller
struct Kacheln {
    o: V,
    h: f32,
    n: [usize; 3],
    k: Vec<(Vec<u32>, Vec<u32>)>,
}

impl Kacheln {
    fn neu(f: &Flaeche, weit: f32) -> Kacheln {
        let o = f.kasten.0.map(|x| x - weit);
        let lang = [0, 1, 2].map(|k| f.kasten.1[k] + weit - o[k]);
        let h = (0.1 * weit).max(lang.iter().fold(0.0, |a: f32, b| a.max(*b)) / 36.0);
        let n = lang.map(|x| (x / h).ceil().max(1.0) as usize);
        let halb = 0.5 * 3f32.sqrt() * h;
        // Was in der Mitte um mehr als die ganze Diagonale weiter weg ist, ist nirgends das Nächste
        let nah = |d: &[f32]| {
            let g = d.iter().copied().fold(f32::MAX, f32::min) + 2.0 * halb + 0.01;
            (0..d.len()).filter(|i| d[*i] <= g).map(|i| i as u32).collect::<Vec<u32>>()
        };
        let k = (0..n[0] * n[1] * n[2]).map(|i| {
            let c = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
            let p = [0, 1, 2].map(|k| o[k] + (c[k] as f32 + 0.5) * h);
            let d: Vec<f32> = (0..f.t.len()).map(|i| laenge(sub(f.am_dreieck(p, i), p))).collect();
            // Der Rand wird nur für Punkte auf der Fläche gebraucht
            let u = if d.iter().any(|d| *d <= halb + 0.01) { nah(&f.umriss.iter().map(|(a, b)| strecke(p, *a, *b)).collect::<Vec<f32>>()) } else { Vec::new() };
            (nah(&d), u)
        }).collect();
        Kacheln { o, h, n, k }
    }

    fn bei(&self, p: V) -> Option<&(Vec<u32>, Vec<u32>)> {
        let c = [0, 1, 2].map(|k| (p[k] - self.o[k]) / self.h);
        if (0..3).any(|k| c[k] < 0.0 || c[k] >= self.n[k] as f32) { return None }
        let c = c.map(|x| x as usize);
        self.k.get(c[0] + self.n[0] * (c[1] + self.n[1] * c[2]))
    }
}

fn laenge(v: V) -> f32 { dot(v, v).sqrt() }

fn auf_strecke(p: V, a: V, b: V) -> V {
    let ab = sub(b, a);
    let t = (dot(sub(p, a), ab) / dot(ab, ab).max(1e-12)).clamp(0.0, 1.0);
    [0, 1, 2].map(|k| a[k] + t * ab[k])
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
    /// Achse, in der beim Drucken die Schichten gestapelt sind; nur für die Reserve
    pub stapel: Option<usize>,
    /// Statt weniger dicker lieber mehrere dünne Streben, die sich verzweigen
    pub verzweigt: bool,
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
    /// Je Lager das erste mit demselben Körper: der wird nur einmal vermessen
    selber: Vec<usize>,
    /// Füße auf der Fläche halten: gilt für die Würfel und die fertige Haut, die Suche nach Wegen
    /// und Fingern hält selbst Abstand vom Rand
    fuss: std::cell::Cell<bool>,
    /// Kantenlänge der Würfel, solange sie ausgewählt werden: auf kleinen Flächen träfe sonst
    /// keiner genau genug
    wuerfel: std::cell::Cell<f32>,
    /// Je Fläche, für die die einfache Regel nicht reicht
    kacheln: Vec<Option<Kacheln>>,
    /// Letzter Punkt mit Lager und Ergebnis: dieselbe Lage wird meist zweimal hintereinander gebraucht
    zuletzt: std::cell::RefCell<(usize, V, Vec<(f32, f32, f32)>)>,
    /// Abstand zum nächsten Hindernis und wie viel davon frei bleibt
    weg: Option<Feld>,
    luft: f32,
    /// Zusätzliche Stege zu Lagern, die sonst in der Luft hingen: Punkte und Radius
    stege: Vec<(V, V, f32)>,
    /// Auflagefläche: Richtung nach außen und Lage entlang davon
    auflage: Option<(V, f32)>,
    /// Mitte aller Lager, dort liegen die Spiegelebenen
    mitte: V,
    /// Verzweigte Streben: je Finger die Punkte entlang der Mittellinie mit dem Radius dort
    finger: Vec<Vec<(V, f32)>>,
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
        match (&self.a.lager[i].rund, &self.koerper[self.selber[i]]) {
            (Some(z), _) => { let (q, t) = z.lage(p); (q - z.r).max(t - z.l) }
            (_, Some(f)) => f.lesen(p),
            _ => f32::MAX,
        }
    }

    /// Material um das Lager (negativ = drin), das Loch darin zählt mit
    fn auge(&self, i: usize, p: V) -> f32 {
        // Bei einer Fläche gibt es kein Material drum herum, hier zählt der Abstand zu ihr
        if let Some(f) = &self.a.lager[i].flaeche { return f.abstand(p, 2.0 * self.a.dicke) }
        match &self.a.lager[i].rund {
            Some(z) => { let (q, t) = z.lage(p); (q - z.r - self.a.rand).max(t - z.l) }
            None => self.lager(i, p) - self.a.rand,
        }
    }

    /// Von `p` aus der nächste Punkt gut in der Wand des Lagers
    fn ins_auge(&self, i: usize, p: V) -> V {
        if let Some(f) = &self.a.lager[i].flaeche {
            let (q, n) = f.naechster(p);
            return [0, 1, 2].map(|k| q[k] + 0.1 * n[k]);
        }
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

    fn augen(&self, p: V) -> f32 { (0..self.a.lager.len()).filter(|i| self.a.lager[*i].flaeche.is_none()).map(|i| self.auge(i, p)).fold(f32::MAX, f32::min) }

    /// Liegt der Punkt an einer angewählten Fläche?
    fn an_flaeche(&self, p: V, nah: f32) -> bool { self.a.lager.iter().filter_map(|l| l.flaeche.as_ref()).any(|f| f.bis_kasten(p) < nah && f.abstand(p, nah) < nah) }

    /// Muss Material sein, soweit es nicht im Weg ist (negativ = ja)
    fn muss(&self, p: V) -> f32 { self.stege.iter().map(|s| strecke(p, s.0, s.1) - s.2).fold(self.augen(p), f32::min) }

    /// Darf kein Material sein (positiv = verboten)
    fn hart(&self, p: V) -> f32 {
        self.genau(p).max(self.frei(p))
    }

    /// Die gewählten Flächen des Körpers von Lager `i`, wenn die einfache Regel für eine einzelne
    /// ebene Fläche nicht reicht: gebogen oder mehrere am selben Körper
    fn gebogen(&self, i: usize) -> bool {
        self.a.lager[i].flaeche.as_ref().is_some_and(|f| f.eben.is_none()) || self.selber.iter().enumerate().any(|(j, s)| j != i && *s == self.selber[i])
    }

    /// Höhe und Seite zur nächsten gewählten Fläche dieses Körpers. An einer gemeinsamen Kante
    /// gilt die Fläche, die mehr erlaubt
    fn naechste_lage(&self, i: usize, p: V, wert: impl Fn(f32, f32) -> f32) -> f32 {
        let mut z = self.zuletzt.borrow_mut();
        if z.0 != self.selber[i] || z.1 != p {
            let (_, _, alle) = &mut *z;
            alle.clear();
            alle.extend((0..self.selber.len()).filter(|j| self.selber[*j] == self.selber[i])
                .filter_map(|j| Some(self.a.lager[j].flaeche.as_ref()?.lage(p, self.kacheln[j].as_ref()?))));
            (z.0, z.1) = (self.selber[i], p);
        }
        let nah = z.2.iter().map(|l| l.0).fold(f32::MAX, f32::min);
        z.2.iter().filter(|l| l.0 < nah + 1e-3).map(|l| wert(l.1, l.2)).fold(f32::MAX, f32::min)
    }

    fn spiel(&self, f: &Flaeche) -> f32 {
        let h = self.wuerfel.get();
        if h > 0.0 && f.innen < 1.5 * h { 0.6 * h } else { 0.0 }
    }

    /// Erst mit Abstand zum Körper darf das Material nach und nach wieder hinter die Fläche: ohne
    /// diesen Verlauf bliebe dort eine Kerbe oder ein ausgefranster Rand
    fn lockern(&self, loch: f32) -> f32 { 0.6 * (loch - 1.2 * self.a.dicke).max(0.0) }

    /// Hält die Füße auf der Fläche, siehe `Flaeche::ueber`
    fn fuss_ueber(&self, i: usize, p: V) -> f32 {
        let hoch = 0.7 * self.a.dicke;
        let Some(f) = &self.a.lager[i].flaeche else { return f32::MIN };
        let spiel = self.spiel(f);
        if !self.gebogen(i) { return f.ueber(p, hoch) - spiel }
        if self.selber[i] != i { return f32::MIN }
        let loch = self.lager(i, p);
        let (zone, auf) = (4.0 * self.a.dicke - loch, self.lockern(loch));
        if zone < 0.0 { return zone }
        self.naechste_lage(i, p, |z, seite| {
            let z = z + auf;
            if z < 0.0 { seite.max(-z) } else { seite - z - 3.0 * (z - 0.5 * hoch).max(0.0) }
        }).min(zone) - spiel
    }

    /// Was nur frei bleiben muss: Zugang zu den Bohrungen und Hindernisse (positiv = verboten)
    fn frei(&self, p: V) -> f32 {
        let zugang = (0..self.a.lager.len()).map(|i| -self.davor(i, p)).fold(f32::MIN, f32::max);
        let zugang = if self.fuss.get() { (0..self.a.lager.len()).map(|i| self.fuss_ueber(i, p)).fold(zugang, f32::max) } else { zugang };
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
            // Neben der gewählten Fläche soll nichts am Körper entlang wachsen: bündig damit ist Schluss
            if l.flaeche.is_some() && self.gebogen(i) {
                let (zone, auf) = (4.0 * self.a.dicke - loch, self.lockern(loch));
                // Noch weiter weg spielt die Regel keine Rolle mehr, sie kostet dort nur Zeit
                if self.selber[i] == i && zone > h.max(-self.a.dicke) {
                    let spiel = l.flaeche.as_ref().map_or(0.0, |f| self.spiel(f));
                    h = h.max((self.naechste_lage(i, p, |z, _| -z) - auf).min(zone) - spiel);
                }
            } else if let Some((n, t)) = l.flaeche.as_ref().and_then(|f| f.eben) {
                h = h.max((t - dot(n, p)).min(1.5 * self.a.dicke - loch));
            }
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

/// So weich verlaufen Finger ineinander, als Anteil der Strebendicke
const VERLAUF: f32 = 0.22;

/// Wo mehrere Finger zusammenlaufen, trägt der weiche Übergang auf und es entstehen Knubbel. Deshalb
/// werden sie dort gerade so viel dünner, dass zusammen die gewünschte Dicke herauskommt.
fn ausgleichen(soll: &[Vec<(V, f32)>], k: f32) -> Vec<Vec<(V, f32)>> {
    let mut ist = soll.to_vec();
    for _ in 0..12 {
        let alt = ist.clone();
        for (l, soll) in ist.iter_mut().zip(soll) {
            for (p, soll) in l.iter_mut().zip(soll) {
                let summe: f32 = alt.iter().map(|l| (-finger_abstand(l, p.0) / k).min(60.0).exp()).sum();
                p.1 = (p.1 - 0.5 * (k * summe.max(1e-20).ln() - soll.1)).clamp(0.35 * soll.1, soll.1);
            }
        }
    }
    ist
}

fn finger_abstand(l: &[(V, f32)], p: V) -> f32 {
    l.windows(2).map(|w| {
        let (ab, ap) = (sub(w[1].0, w[0].0), sub(p, w[0].0));
        let t = (dot(ap, ab) / dot(ab, ab).max(1e-12)).clamp(0.0, 1.0);
        let q = [0, 1, 2].map(|a| ap[a] - t * ab[a]);
        dot(q, q).sqrt() - w[0].1 - t * (w[1].1 - w[0].1)
    }).fold(f32::MAX, f32::min)
}

/// Abstand zu den Fingern, an den Verzweigungen weich ineinander verlaufend (`k` mm)
fn finger_feld(r: &Raster, finger: &[Vec<(V, f32)>], k: f32, weit: f32) -> Vec<f32> {
    let mut summe = vec![0.0f32; r.anzahl()];
    let fern = weit + 5.0 * k;
    for l in finger {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (p, q) in l {
            (0..3).for_each(|a| { lo[a] = lo[a].min(p[a] - q - fern); hi[a] = hi[a].max(p[a] + q + fern); });
        }
        let von = [0, 1, 2].map(|a| ((lo[a] - r.o[a]) / r.h).floor().clamp(0.0, r.n[a] as f32) as usize);
        let bis = [0, 1, 2].map(|a| ((hi[a] - r.o[a]) / r.h).ceil().clamp(0.0, r.n[a] as f32) as usize);
        for z in von[2]..bis[2] {
            for y in von[1]..bis[1] {
                for x in von[0]..bis[0] {
                    let p = r.ort(x, y, z);
                    let d = finger_abstand(l, p);
                    if d < fern {
                        summe[x + r.n[0] * (y + r.n[1] * z)] += (-d / k).min(60.0).exp();
                    }
                }
            }
        }
    }
    summe.into_iter().map(|s| if s > 0.0 { -k * s.ln() } else { weit }).collect()
}

/// Stäbe, die im Leeren enden. Das Material wird nach dem Weg zum nächsten Lager in Scheiben
/// zerlegt; Scheiben mit nur einem Nachbarn sind Enden und werden der Reihe nach abgezupft. Übrig
/// bleibt, was zwischen Lagern liegt. Beulen kürzer als `lang` (in Würfeln) dürfen bleiben.
/// Ergebnis: Nummer des Astes je Würfel, 0 = keiner.
fn blindenden(n: [usize; 3], stoff: &[bool], lager: &[usize], lang: f32) -> Vec<u32> {
    let kosten: Vec<f32> = stoff.iter().map(|s| f32::from(u8::from(*s))).collect();
    let d = wege(n, &kosten, lager).0;
    // Dicker als der längste Schritt (√3), sonst überspringt der Weg eine Scheibe
    let scheibe = |i: usize| (d[i] / 1.8) as u32;
    let da = |i: usize| stoff[i] && d[i] < f32::MAX;
    let mut teil = vec![u32::MAX; stoff.len()];
    // Je Teil: kürzester und längster Weg, gehört zu einem Lager
    let mut teile: Vec<(f32, f32, bool)> = Vec::new();
    for i in 0..stoff.len() {
        if !da(i) || teil[i] != u32::MAX {
            continue;
        }
        let t = teile.len() as u32;
        let mut neu = (f32::MAX, 0.0f32, false);
        let mut offen = vec![i];
        teil[i] = t;
        while let Some(k) = offen.pop() {
            neu = (neu.0.min(d[k]), neu.1.max(d[k]), neu.2 || d[k] == 0.0);
            nachbarn(n, k, true, |j, _| if da(j) && teil[j] == u32::MAX && scheibe(j) == scheibe(k) {
                teil[j] = t;
                offen.push(j);
            });
        }
        teile.push(neu);
    }
    let mut kanten = vec![std::collections::BTreeSet::new(); teile.len()];
    for i in (0..stoff.len()).filter(|i| da(*i)) {
        nachbarn(n, i, true, |j, _| if da(j) && teil[j] != teil[i] {
            kanten[teil[i] as usize].insert(teil[j]);
        });
    }
    // Von den Enden her abzupfen und merken, woran jedes Stück hing
    let mut an_wem = vec![u32::MAX; teile.len()];
    let mut reihe = Vec::new();
    let mut offen: Vec<usize> = (0..teile.len()).filter(|t| !teile[*t].2 && kanten[*t].len() <= 1).collect();
    while let Some(t) = offen.pop() {
        reihe.push(t);
        let Some(k) = kanten[t].pop_first() else { continue };
        an_wem[t] = k;
        let k = k as usize;
        kanten[k].remove(&(t as u32));
        if !teile[k].2 && kanten[k].len() == 1 {
            offen.push(k);
        }
    }
    // Länge jedes abgezupften Astes vom Ansatz bis zur Spitze
    let mut spitze: Vec<f32> = teile.iter().map(|t| t.1).collect();
    let mut ab = vec![0u32; teile.len()];
    let mut aeste = 0;
    for t in &reihe {
        if an_wem[*t] != u32::MAX {
            let k = an_wem[*t] as usize;
            spitze[k] = spitze[k].max(spitze[*t]);
        }
    }
    let gezupft: std::collections::BTreeSet<usize> = reihe.iter().copied().collect();
    for t in reihe.iter().rev() {
        let k = an_wem[*t];
        ab[*t] = if k == u32::MAX {
            0
        } else if gezupft.contains(&(k as usize)) {
            ab[k as usize]
        } else if spitze[*t] - teile[*t].0 > lang {
            aeste += 1;
            aeste
        } else {
            0
        };
    }
    teil.iter().map(|t| if *t == u32::MAX { 0 } else { ab[*t as usize] }).collect()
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
        self.lager.iter().map(|l| l.kasten()).reduce(|a, b| ([0, 1, 2].map(|k| a.0[k].min(b.0[k])), [0, 1, 2].map(|k| a.1[k].max(b.1[k])))).unwrap_or_default()
    }

    /// Eine runde Fläche ist manchmal an einer Naht geteilt. Sind beide Hälften gewählt, werden sie
    /// wieder eine: sonst rechnet jede für sich, und an anderen Körpern ohne Naht kommt etwas
    /// anderes heraus. Kanten bleiben Kanten
    pub fn naehte_schliessen(&mut self) {
        let wo = |a: &Auftrag, i: usize| (a.fest.contains(&i), a.lasten.iter().map(|l| l.0.contains(&i)).collect::<Vec<_>>());
        let mut i = 0;
        while i < self.lager.len() {
            let j = (i + 1..self.lager.len()).find(|j| {
                let (a, b) = (&self.lager[i], &self.lager[*j]);
                let (Some(f), Some(g)) = (&a.flaeche, &b.flaeche) else { return false };
                a.name == b.name && wo(self, i) == wo(self, *j) && f.naht(g)
            });
            let Some(j) = j else { i += 1; continue };
            let dazu = self.lager.remove(j).flaeche;
            if let (Some(f), Some(g)) = (&mut self.lager[i].flaeche, dazu) { *f = f.mit(&g) }
            let neu = |l: &mut Vec<usize>| { l.retain(|k| *k != j); l.iter_mut().filter(|k| **k > j).for_each(|k| *k -= 1) };
            neu(&mut self.fest);
            self.lasten.iter_mut().for_each(|l| neu(&mut l.0));
        }
    }

    /// Symmetrie geht nur, wenn zu jedem Lager auf der anderen Seite ein gleiches liegt.
    fn gleich_pruefen(&self) -> Result<(), String> {
        let k = self.lager_kasten();
        for a in (0..3).filter(|a| self.gleich[*a]) {
            let um = |b: (V, V)| { let (mut b, m) = (b, k.0[a] + k.1[a]); (b.0[a], b.1[a]) = (m - b.1[a], m - b.0[a]); b };
            let passt = |x: (V, V), y: (V, V)| (0..3).all(|i| (x.0[i] - y.0[i]).abs() < 0.1 && (x.1[i] - y.1[i]).abs() < 0.1);
            // Eine Fläche kann auf einer Seite geteilt sein, etwa an der Naht eines Zylinders: dann
            // zählen alle gewählten Flächen des Körpers zusammen
            let ganz = |l: &Lager| self.lager.iter().filter(|m| l.flaeche.is_some() && m.flaeche.is_some() && m.name == l.name).map(|m| m.kasten())
                .fold(l.kasten(), |a, b| ([0, 1, 2].map(|k| a.0[k].min(b.0[k])), [0, 1, 2].map(|k| a.1[k].max(b.1[k]))));
            if let Some(l) = self.lager.iter().find(|l| !self.lager.iter().any(|m| passt(um(l.kasten()), m.kasten()) || passt(um(ganz(l)), ganz(m)))) {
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
        self.lager.iter().for_each(|l| dazu(l.kasten(), self.rand));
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
        let selber: Vec<usize> = self.lager.iter().enumerate().map(|(i, l)| if l.flaeche.is_none() { i } else {
            self.lager.iter().position(|m| m.flaeche.is_some() && m.name == l.name).unwrap_or(i)
        }).collect();
        let koerper = self.lager.iter().enumerate().map(|(i, l)| match l.rund {
            _ if selber[i] != i => None,
            None if l.flaeche.is_some() => Some(Feld::neu(&l.netz, weit(kasten, 2.0), 1_200_000.0)),
            Some(_) => None,
            None => Some(Feld::neu(&l.netz, weit(l.netz.kasten(), self.rand + 2.0), 300_000.0)),
        }).collect();
        let mut raum = Raum { a: self, kasten, koerper, selber, fuss: std::cell::Cell::new(false), wuerfel: std::cell::Cell::new(0.0), kacheln: Vec::new(), zuletzt: std::cell::RefCell::new((usize::MAX, [0.0; 3], Vec::new())), weg, luft: self.abstand, stege: Vec::new(), auflage: self.auflage(), mitte, finger: Vec::new() };
        raum.kacheln = (0..self.lager.len()).map(|i| self.lager[i].flaeche.as_ref().filter(|_| raum.gebogen(i)).map(|f| Kacheln::neu(f, 5.0 * self.dicke + 1.0))).collect();
        raum
    }

    /// Volumen der Augen (mm³), das wirklich Platz hat, je Lager. Fehler, wenn eins im Weg steht.
    fn augen_volumen(&self, raum: &Raum) -> Result<Vec<f32>, String> {
        self.lager.iter().enumerate().map(|(i, l)| {
            if l.flaeche.is_some() { return Ok(0.0) }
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
        raum.fuss.set(true);
        raum.wuerfel.set(h);
        let mut frei: Vec<bool> = (0..r.anzahl()).map(|i| { let p = mitte_von(&r, i); raum.hart(p) < 0.0 && (raum.muss(p) < 0.0 || erlaubt(p)) }).collect();
        raum.wuerfel.set(0.0);
        raum.fuss.set(false);
        // Direkt hinter jeder gewählten Fläche liegt eine Schicht vom Nachbarteil. Sie rechnet mit,
        // damit Kraft und Halt auf der ganzen Fläche ankommen, gehört aber nicht zur fertigen Form
        let platte: Vec<Vec<usize>> = self.lager.iter().map(|l| l.flaeche.as_ref().map_or(Vec::new(), |f| (0..frei.len()).filter(|z| f.dahinter(mitte_von(&r, *z), 1.3 * h)).collect())).collect();
        platte.iter().flatten().for_each(|z| frei[*z] = true);
        // Würfel am Lager: alle, die ihm etwa so nah sind wie der nächste
        let an: Vec<Vec<usize>> = (0..self.lager.len()).map(|i| {
            if self.lager[i].flaeche.is_some() { return platte[i].clone() }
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
            if self.lager[i].flaeche.is_some() { return k }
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
        let mut nachbar = vec![false; aktiv.len()];
        for i in platte.iter().flatten() {
            if let Ok(z) = aktiv.binary_search(&(*i as u32)) { nachbar[z] = true }
        }
        Ok(Stufe { g: Gitternetz { r, aktiv, knoten, stehen, nachbar }, fest, lasten, an })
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
        // Zwischen breiten Flächen stehen mehrere Streben, und die laufen schräg: mehr Material.
        // Es zählt die kleinste Fläche, runde Lager und ganze Körper haben keine Breite
        let breite = self.lager.iter().map(|l| l.flaeche.as_ref().map_or(0.0, |f| { let d = sub(f.kasten.1, f.kasten.0); 0.25 * dot(d, d) })).fold(f32::MAX, f32::min);
        if breite > 0.0 { quadrate *= 1.0 + (breite * (self.lager.len() - 1) as f32 / quadrate.max(1.0)).min(2.0); }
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
        let mut grob_streben = streben.max(14.0 * a.g.r.h * a.g.r.h * lang);

        // Grob im ganzen Block
        let f = Formauftrag {
            fest: Vec::new(), lasten: Vec::new(), halten: Vec::new(), filter: 0.7, rand: self.rand, anteil: 0.0, dicke: self.dicke,
            gleich: self.gleich, durch: None, druck: None, elemente: 0, runden: (self.runden * 2 / 5).max(12), e_modul: self.e_modul,
            // Der Block ist fast leer: mit etwas mehr Rest darin bleibt das Gleichungssystem gutmütig
            leer: (1e-2, 3e-3), zuviel: 1.0, exponent: (1.0, 3.0), schritte: 50, scharf: 1.0, rest: (3e-2, 2e-2), verbraucht: || 0.0, sucht: false, rund: false,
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
        let mut cg = 0;
        let mut versuch = 0;
        let grob = loop {
            let mut u: Vec<U> = a.lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
            let gleich = grob_streben / (a.g.aktiv.len() as f32 * a.g.r.h.powi(3));
            let von = 0.06 + 0.07 * versuch as f32;
            let grob = f.optimieren(&a.g, &mut loeser, &a.lasten, &mut u, start(&a.g, &|_| gleich), ziel(&a.g, grob_streben), false, &|t, was| melden(von + 0.07 * t, was))?;
            cg += grob.cg;
            // Mit zu wenig Material reißt die grobe Form manchmal mitten im Weg der Kraft ab. Die
            // feine Rechnung käme davon nicht mehr los, also lieber noch einmal mit mehr
            let mut dicht = vec![false; a.g.r.anzahl()];
            a.g.aktiv.iter().zip(&grob.dichte).for_each(|(i, d)| dicht[*i as usize] = *d > 0.3);
            let da = fluten(n, &dicht, self.fest.iter().flat_map(|i| a.an[*i].iter().copied()));
            let haelt = self.lasten.iter().flat_map(|l| &l.0).all(|i| a.an[*i].iter().any(|k| da[*k]));
            if haelt || versuch == 2 {
                break grob;
            }
            grob_streben *= 1.6;
            versuch += 1;
        };
        drop(loeser);

        // Hängt ein Lager in der Luft, bekommt es einen eigenen Steg auf dem kürzesten Weg
        let mut dichte = vec![0.0f32; a.g.r.anzahl()];
        a.g.aktiv.iter().zip(&grob.dichte).for_each(|(i, d)| dichte[*i as usize] = *d);
        let stoff: Vec<bool> = dichte.iter().map(|d| *d > 0.12).collect();
        // Hier nur als Korridor, damit der feine Bereich alle Lager erreicht. Echte Stege kommen
        // erst ganz am Ende dazu, sonst nähmen sie den Streben die Kraft weg.
        self.anbinden(&mut raum, &a, &stoff, &dichte);
        let korridor = std::mem::take(&mut raum.stege);
        let mut finger = Vec::new();
        if self.verzweigt {
            // Wie weit das Stabwerk ausholen darf, hängt vom Teil ab: ausprobieren, das steifste gewinnt
            let mut beste = f64::MAX;
            for (q, zone) in [0.1f32, 0.2, 0.35].iter().enumerate() {
                if let Some((w, f)) = self.finger(&raum, &a, &dichte, streben, *zone, &|t| melden(0.22 + 0.05 * (q as f32 + t), &tx!("Verzweigungen suchen", "Finding the branches"))) {
                    if w < beste { (beste, finger) = (w, f) }
                }
            }
        }
        if !finger.is_empty() {
            raum.finger = finger;
            let form = self.aus_fingern(&mut raum, streben, cg, &melden);
            // Klappt es damit nicht, dann eben ohne Verzweigungen
            if let Ok(f) = form {
                if f.werte.iter().all(|w| w.0.is_finite() && w.1.is_finite()) { return Ok(f) }
            }
            raum.finger = Vec::new();
            raum.luft = self.abstand;
            raum.stege.clear();
        }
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
            let k = l.kasten();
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
        let f = Formauftrag { runden: self.runden, exponent: (2.0, 3.0), schritte: 80, scharf: 8.0, zuviel: 0.0, leer: (1e-2, 1e-3), rest: (2e-2, 8e-3), verbraucht: || 0.0, sucht: false, rund: false, ..f };
        let mut loeser = Loeser::neu(b.g.r.n, &b.g.knoten, b.fest.clone());
        let mut u: Vec<U> = b.lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        let vorher = start(&b.g, &|p| weich(&a.g.r, &dichte, p));
        let mut fein = f.optimieren(&b.g, &mut loeser, &b.lasten, &mut u, vorher, ziel(&b.g, streben), false, &|t, was| melden(0.3 + 0.4 * t, was))?;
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
            fein = f.optimieren(&b.g, &mut loeser, &b.lasten, &mut u, vorher, ziel(&b.g, streben), false, &|t, was| melden(von + 0.08 * t, was))?;
            cg += fein.cg;
            durchgang += 1;
        }

        melden(0.86, &tx!("Glatte Form erzeugen", "Building the smooth shape"));
        // Das Glätten darf die Luft zum Hindernis nicht aufbrauchen
        raum.luft += 0.1 * b.g.r.h;
        let (mut netz, mut lose, mut grenze, mut rf, mut voll, mut roh) = self.haut(&raum, &b.g.r, &feld, streben)?;
        // Was im Leeren endet, trägt nichts: weg damit, das Material kommt den Streben zugute.
        // Gesucht wird in der fertigen Form: das Runden trennt dünne Brücken, die im Feld noch halten
        // Wie stark jeder Würfel mitträgt, gemessen am Durchschnitt des Teils (schlimmster Lastfall)
        let mut kraft = vec![0.0f32; b.g.r.anzahl()];
        for u in &u {
            let e: Vec<f32> = loeser.energie(u).into_iter().zip(&fein.dichte).map(|(e, d)| e * d.powi(3)).collect();
            let (summe, menge) = e.iter().zip(&fein.dichte).zip(&b.g.stehen).filter(|(_, s)| !**s).fold((0.0f32, 1e-9f32), |a, ((e, d), _)| (a.0 + e, a.1 + d));
            b.g.aktiv.iter().zip(&e).for_each(|(i, e)| kraft[*i as usize] = kraft[*i as usize].max(e * menge / summe.max(1e-30)));
        }
        for runde in 0..4 {
            let augen: Vec<usize> = (0..voll.len()).filter(|i| voll[*i] && { let p = mitte_von(&rf, *i); raum.augen(p) < 0.0 || raum.an_flaeche(p, 1.8 * rf.h) }).collect();
            let aeste = blindenden(rf.n, &voll, &augen, (0.5 * self.dicke / rf.h).max(2.0));
            let r = b.g.r;
            let zelle = |p: V| {
                let z = [0, 1, 2].map(|k| ((p[k] - r.o[k]) / r.h).round().clamp(0.0, r.n[k] as f32 - 1.0) as usize);
                z[0] + r.n[0] * (z[1] + r.n[1] * z[2])
            };
            // Nach der Form allein sähen auch Flanken dicker Teile wie Enden aus: weg darf nur, was
            // keine Kraft trägt
            let mut traegt = vec![(0.0f32, 0.0f32); aeste.iter().max().map_or(0, |m| *m as usize) + 1];
            for i in (0..aeste.len()).filter(|i| aeste[*i] > 0) {
                let t = &mut traegt[aeste[i] as usize];
                *t = (t.0 + kraft[zelle(mitte_von(&rf, i))], t.1 + 1.0);
            }
            let grenzwert = 0.05;
            let enden: Vec<bool> = aeste.iter().map(|a| *a > 0 && traegt[*a as usize].0 < grenzwert * traegt[*a as usize].1).collect();
            if runde == 3 {
                break;
            }
            // Was Kraft trägt und trotzdem im Leeren endet, ist beim Abrunden abgerissen: flicken
            let mut risse = 0;
            for a in (1..traegt.len()).filter(|a| traegt[*a].0 >= grenzwert * traegt[*a].1) {
                let Some(weg) = self.riss(&raum, &rf, &voll, &roh, &aeste, a as u32) else { continue };
                risse += 1;
                for w in weg.windows(2) {
                    let paare: Vec<(V, V)> = raum.bilder(w[0]).zip(raum.bilder(w[1])).collect();
                    raum.stege.extend(paare.into_iter().map(|(a, b)| (a, b, 0.5 * self.dicke)));
                }
            }
            if risse == 0 && !enden.contains(&true) {
                break;
            }
            let (mut weg, mut stoff) = (vec![false; r.anzahl()], vec![false; r.anzahl()]);
            for i in (0..voll.len()).filter(|i| voll[*i]) {
                let z = zelle(mitte_von(&rf, i));
                if enden[i] { weg[z] = true } else { stoff[z] = true }
            }
            (0..weg.len()).for_each(|z| weg[z] &= !stoff[z]);
            // Auch den dünnen Saum darum herum, sonst bleibt ein Schatten stehen
            let mut saum = weg.clone();
            for _ in 0..3 {
                let alt = saum.clone();
                for i in (0..alt.len()).filter(|i| !alt[*i] && !stoff[*i] && feld[*i] > 0.0) {
                    let (mut dran, mut bleibt) = (false, false);
                    nachbarn(b.g.r.n, i, true, |j, _| { dran |= alt[j]; bleibt |= stoff[j]; });
                    saum[i] = dran && !bleibt;
                }
            }
            (0..feld.len()).filter(|i| saum[*i]).for_each(|i| feld[i] = 0.0);
            raum.stege.retain(|s| !weg[zelle([0, 1, 2].map(|k| 0.5 * (s.0[k] + s.1[k])))]);
            for (i, s) in b.g.aktiv.iter().zip(&mut b.g.stehen) {
                *s = *s && !weg[*i as usize] || raum.muss(mitte_von(&b.g.r, *i as usize)) < 0.0;
            }
            (netz, lose, grenze, rf, voll, roh) = self.haut(&raum, &b.g.r, &feld, streben)?;
        }
        // Lieber eine klare Meldung als ein Teil, das nicht zusammenhält
        if lose > 0 {
            return Err(tx!("Mit diesen Einstellungen reißt die Form auseinander. Bitte mehr Material erlauben, dickere Streben oder eine andere Genauigkeit wählen.", "With these settings the shape falls apart. Please allow more material, or choose thicker struts or another accuracy."));
        }
        melden(0.93, &tx!("Fertige Form nachrechnen", "Checking the finished shape"));
        let da: Vec<bool> = b.g.aktiv.iter().zip(&b.g.stehen)
            .map(|(i, s)| *s || weich(&b.g.r, &feld, mitte_von(&b.g.r, *i as usize)) > grenze).collect();
        // Diese Zahlen sieht man am Ende, dafür darf der Löser länger arbeiten
        let f = Formauftrag { schritte: 600, ..f };
        let werte = f.nachrechnen(&b.g, &mut loeser, &b.lasten, &mut u, &da, &mut cg);
        let zusatz = f.zusatz(&b.g, &loeser, &u, &da, self.stapel);
        Ok(Form { belastung: Belastung::neu(&b.g, &u, &da), gerissen: false, netz, verzweigt: false, lose, schritt: b.g.r.h, werte, zusatz, voll: voll_steif, cg })
    }

    /// Verzweigte Finger zwischen den Lagern als Stabwerk
    fn finger(&self, raum: &Raum, s: &Stufe, dichte: &[f32], streben: f32, zone: f32, melden: &dyn Fn(f32)) -> Option<(f64, Vec<Vec<(V, f32)>>)> {
        let abstand = |a: V, b: V| { let d = sub(a, b); dot(d, d).sqrt() };
        // Ansätze an den Lagern, möglichst weit auseinander
        let (mut knoten, mut lager): (Vec<V>, Vec<usize>) = (Vec::new(), Vec::new());
        for (i, an) in s.an.iter().enumerate() {
            let orte: Vec<V> = an.iter().map(|k| raum.ins_auge(i, mitte_von(&s.g.r, *k))).filter(|p| raum.hart(*p) < 0.0).collect();
            // Auf einer Fläche weit genug vom Rand weg, damit der ganze Finger Platz hat
            let innen: Vec<V> = self.lager[i].flaeche.iter().flat_map(|f| orte.iter().copied().filter(|p| f.zum_umriss(*p) > 0.72 * self.dicke)).collect();
            let orte = if innen.is_empty() { orte } else { innen };
            let mut meine: Vec<V> = Vec::new();
            while meine.len() < 14 {
                let fern = |p: &V| meine.iter().map(|q| abstand(*p, *q)).fold(f32::MAX, f32::min);
                let Some(p) = orte.iter().max_by(|a, b| fern(a).total_cmp(&fern(b))).filter(|p| fern(p) > 0.6 * self.dicke) else { break };
                meine.push(*p);
            }
            for p in meine.into_iter().flat_map(|p| raum.bilder(p).collect::<Vec<_>>()) {
                let j = (0..s.an.len()).min_by(|a, b| raum.auge(*a, p).total_cmp(&raum.auge(*b, p))).unwrap_or(i);
                if !knoten.iter().zip(&lager).any(|(q, l)| *l == j && abstand(p, *q) < 0.3 * self.dicke) {
                    knoten.push(p);
                    lager.push(j);
                }
            }
        }
        // Knoten im Freien, dort wo die grobe Rechnung Material haben wollte
        let mut nah = dichte.to_vec();
        zelt(&mut nah, s.g.r.n, (3.0 * self.dicke / s.g.r.h).max(2.5));
        let mut orte: Vec<usize> = s.g.aktiv.iter().map(|i| *i as usize).filter(|i| {
            let p = mitte_von(&s.g.r, *i);
            raum.hart(p) < -0.6 * self.dicke && raum.augen(p) > 0.8 * self.dicke
        }).collect();
        orte.sort_unstable_by(|a, b| nah[*b].total_cmp(&nah[*a]));
        orte.truncate((orte.len() as f32 * zone) as usize);
        // Gemischte, aber immer gleiche Reihenfolge
        orte.sort_unstable_by_key(|i| (*i as u32).wrapping_mul(2_654_435_761));
        let am_lager = knoten.len();
        let mut weit = 2.0 * self.dicke;
        loop {
            knoten.truncate(am_lager);
            for i in &orte {
                let mut p = mitte_von(&s.g.r, *i);
                // Knapp neben einer Spiegelebene: genau darauf
                (0..3).filter(|k| self.gleich[*k]).for_each(|k| if (p[k] - raum.mitte[k]).abs() < 0.5 * weit { p[k] = raum.mitte[k] });
                if raum.hart(p) < -0.55 * self.dicke && knoten[am_lager..].iter().all(|q| abstand(p, *q) > weit) {
                    for q in raum.bilder(p) {
                        if knoten[am_lager..].iter().all(|k| abstand(q, *k) > 0.01) { knoten.push(q) }
                    }
                }
            }
            if knoten.len() - am_lager <= 200 { break }
            weit *= 1.08;
        }
        let eigen = |i: usize| lager.get(i).copied();
        // Alle Stäbe, die frei durchkommen
        let frei_durch = |knoten: &[V], i: usize, j: usize| {
            let (a, b) = (knoten[i], knoten[j]);
            let n = ((abstand(a, b) / (0.35 * self.dicke)).ceil() as usize).max(2);
            (1..n).all(|q| {
                let t = q as f32 / n as f32;
                let p = [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k]));
                let am = [eigen(i), eigen(j)].iter().flatten().any(|o| raum.auge(*o, p) < 0.5 * self.dicke);
                let fremd = (0..s.an.len()).filter(|o| Some(*o) != eigen(i) && Some(*o) != eigen(j)).any(|o| raum.auge(o, p) < 0.5 * self.dicke);
                !fremd && raum.hart(p) < if am { 0.0 } else { -0.5 * self.dicke }
            })
        };
        let mut staebe = Vec::new();
        for i in 0..knoten.len() {
            for j in i + 1..knoten.len() {
                let (a, b) = (knoten[i], knoten[j]);
                let l = abstand(a, b);
                if eigen(i).is_some() && eigen(i) == eigen(j) || l > 4.0 * weit || l < 0.8 * self.dicke {
                    continue;
                }
                if frei_durch(&knoten, i, j) { staebe.push((i, j)) }
            }
        }
        let mut starr = Vec::new();
        for i in 0..am_lager {
            (i + 1..am_lager).filter(|j| lager[i] == lager[*j]).for_each(|j| starr.push((i, j)));
        }
        // Spiegelbilder eines Stabs zusammenfassen
        let finden = |p: V| (0..knoten.len()).min_by(|a, b| abstand(knoten[*a], p).total_cmp(&abstand(knoten[*b], p))).unwrap();
        let bild: Vec<Vec<usize>> = knoten.iter().map(|p| raum.bilder(*p).map(finden).collect()).collect();
        let nummer: HashMap<(usize, usize), usize> = staebe.iter().enumerate().map(|(i, s)| (*s, i)).collect();
        let gruppe: Vec<usize> = staebe.iter().enumerate().map(|(i, (a, b))| {
            bild[*a].iter().zip(&bild[*b]).filter_map(|(a, b)| nummer.get(&(*a.min(b), *a.max(b)))).copied().min().unwrap_or(i).min(i)
        }).collect();
        let lasten = self.lasten.iter().map(|(an, k)| {
            let wo: Vec<usize> = (0..am_lager).filter(|i| an.contains(&lager[*i])).collect();
            wo.iter().map(|i| (*i, k.map(|x| x / wo.len() as f32))).collect()
        }).collect();
        let fest = (0..knoten.len()).map(|i| eigen(i).is_some_and(|l| self.fest.contains(&l))).collect();
        let dick = 0.785 * self.dicke * self.dicke;
        let f = crate::fachwerk::Fachwerk { knoten, fest, staebe, starr, lasten, gruppe, stab: dick };
        let a = f.loesen(0.6 * streben, dick, 0.7 * self.dicke, 60, melden);
        // Viele dünne oder wenige kräftige Stäbe behalten? Auch das entscheidet die Steifigkeit
        [0.35, 0.15].iter().filter_map(|ab| self.aufbauen(raum, &f, &a, ab * dick, streben, &lager, &bild, &frei_durch)).min_by(|x, y| x.0.total_cmp(&y.0))
    }

    /// Aus den Querschnitten des Stabwerks fertige Finger machen, dazu ihre Nachgiebigkeit
    #[allow(clippy::too_many_arguments)]
    fn aufbauen(&self, raum: &Raum, f: &crate::fachwerk::Fachwerk, a: &[f32], ab: f32, streben: f32, lager: &[usize], bild: &[Vec<usize>],
        frei_durch: &dyn Fn(&[V], usize, usize) -> bool) -> Option<(f64, Vec<Vec<(V, f32)>>)> {
        let abstand = |a: V, b: V| { let d = sub(a, b); dot(d, d).sqrt() };
        let (am_lager, dick) = (lager.len(), 0.785 * self.dicke * self.dicke);
        let eigen = |i: usize| lager.get(i).copied();
        // Aufräumen: Stäbe, die im Leeren enden, weg; einfache Knicke gerade ziehen
        let mut da: Vec<(usize, usize)> = (0..a.len()).filter(|i| a[*i] > ab).map(|i| f.staebe[i]).collect();
        // Hält das Stabwerk die belasteten Lager überhaupt?
        let haelt = |da: &[(usize, usize)]| {
            let mut g: Vec<usize> = (0..f.knoten.len()).collect();
            loop {
                let mut ruhe = true;
                for (a, b) in da.iter().chain(&f.starr) {
                    let m = g[*a].min(g[*b]);
                    if g[*a] != m || g[*b] != m { (g[*a], g[*b]) = (m, m); ruhe = false }
                }
                if ruhe { break }
            }
            self.lasten.iter().flat_map(|l| &l.0).all(|l| (0..am_lager).filter(|i| lager[*i] == *l).any(|i| (0..am_lager).any(|j| f.fest[j] && g[i] == g[j])))
        };
        if !haelt(&da) { return None }
        // Was das Stabwerk nicht braucht, wird auf dem kürzesten Weg angebunden
        loop {
            let mut gruppe: Vec<usize> = (0..f.knoten.len()).collect();
            fn oben(g: &[usize], mut i: usize) -> usize { while g[i] != i { i = g[i] } i }
            for (a, b) in da.iter().chain(&f.starr) {
                let (x, y) = (oben(&gruppe, *a), oben(&gruppe, *b));
                gruppe[x.max(y)] = x.min(y);
            }
            let haupt = oben(&gruppe, (0..am_lager).find(|i| lager[*i] == self.lasten[0].0[0]).unwrap_or(0));
            if (0..am_lager).all(|i| oben(&gruppe, i) == haupt) { break }
            let mut d: Vec<f32> = (0..f.knoten.len()).map(|i| if oben(&gruppe, i) == haupt { 0.0 } else { f32::MAX }).collect();
            let mut von = vec![usize::MAX; d.len()];
            loop {
                let mut ruhe = true;
                for (a, b) in &f.staebe {
                    let l = abstand(f.knoten[*a], f.knoten[*b]) + 0.7 * self.dicke;
                    for (a, b) in [(*a, *b), (*b, *a)] {
                        if d[a] + l < d[b] - 1e-3 { d[b] = d[a] + l; von[b] = a; ruhe = false }
                    }
                }
                if ruhe { break }
            }
            let Some(mut k) = (0..am_lager).filter(|i| oben(&gruppe, *i) != haupt && d[*i] < f32::MAX).min_by(|a, b| d[*a].total_cmp(&d[*b])) else { return None };
            while von[k] != usize::MAX {
                for (a, b) in bild[k].iter().zip(&bild[von[k]]) {
                    let s = (*a.min(b), *a.max(b));
                    if !da.contains(&s) { da.push(s) }
                }
                k = von[k];
            }
        }
        for _ in 0..200 {
            let mut an = vec![Vec::new(); f.knoten.len()];
            da.iter().for_each(|s| { an[s.0].push(s.1); an[s.1].push(s.0) });
            let vorher = da.len();
            da.retain(|s| [s.0, s.1].iter().all(|k| *k < am_lager || an[*k].len() > 1));
            // Ein Lager zählt als ein Punkt. Was nach dem Entfernen eines Punkts kein anderes Lager
            // mehr erreicht, hing nur daran und trägt nichts
            let punkt = |k: usize| eigen(k).unwrap_or(1000 + k);
            let mut punkte: Vec<usize> = da.iter().flat_map(|s| [punkt(s.0), punkt(s.1)]).collect();
            punkte.sort_unstable();
            punkte.dedup();
            for weg in punkte {
                let mut gut: HashSet<usize> = da.iter().flat_map(|s| [punkt(s.0), punkt(s.1)]).filter(|p| *p < 1000 && *p != weg).collect();
                loop {
                    let vorher = gut.len();
                    for s in &da {
                        let (a, b) = (punkt(s.0), punkt(s.1));
                        if a != weg && b != weg && (gut.contains(&a) || gut.contains(&b)) { gut.insert(a); gut.insert(b); }
                    }
                    if gut.len() == vorher { break }
                }
                da.retain(|s| [punkt(s.0), punkt(s.1)].iter().any(|p| gut.contains(p)));
            }
            if da.len() < vorher { continue }
            // Knoten mit nur zwei Stäben, deren Nachbarn selbst keine solchen sind
            let knick = |k: usize| k >= am_lager && an[k].len() == 2 && {
                let (a, b) = (an[k][0], an[k][1]);
                let paar = (a.min(b), a.max(b));
                !(eigen(a).is_some() && eigen(a) == eigen(b)) && !da.contains(&paar) && frei_durch(&f.knoten, a, b)
            };
            let weg: Vec<usize> = (am_lager..f.knoten.len()).filter(|k| knick(*k)).collect();
            let weg: Vec<usize> = weg.iter().copied().filter(|k| !an[*k].iter().any(|j| weg.contains(j))).collect();
            if weg.is_empty() { break }
            da.retain(|s| !weg.contains(&s.0) && !weg.contains(&s.1));
            weg.iter().for_each(|k| da.push((an[*k][0].min(an[*k][1]), an[*k][0].max(an[*k][1]))));
            da.sort_unstable();
            da.dedup();
        }
        if da.is_empty() { return None }
        // Noch einmal nur mit diesen Stäben: jetzt so dick, wie es ihre Kraft verlangt
        let nummer: HashMap<(usize, usize), usize> = da.iter().enumerate().map(|(i, s)| (*s, i)).collect();
        let gruppe = da.iter().enumerate().map(|(i, (a, b))| {
            bild[*a].iter().zip(&bild[*b]).filter_map(|(a, b)| nummer.get(&(*a.min(b), *a.max(b)))).copied().min().unwrap_or(i).min(i)
        }).collect();
        let f = crate::fachwerk::Fachwerk { staebe: da, gruppe, ..f.clone() };
        // Kein Finger viel dicker als die anderen, außer das Material passt sonst nicht unter
        let laenge: f32 = f.staebe.iter().map(|s| abstand(f.knoten[s.0], f.knoten[s.1])).sum();
        let (a, weich) = f.dicken(streben, (3.0 * dick).max(1.5 * streben / laenge));
        // Dünner als erlaubt geht nicht: was dadurch schwerer wird, zählt mit
        let schwer: f32 = f.staebe.iter().zip(&a).map(|(s, a)| abstand(f.knoten[s.0], f.knoten[s.1]) * a.max(dick)).sum();
        let note = weich * f64::from((schwer / streben).max(0.7));
        // Mittellinien in Stücke teilen und wie ein gespanntes Netz glatt ziehen: weiche Bögen
        const TEILE: usize = 8;
        let mut linien: Vec<Vec<V>> = f.staebe.iter().map(|s| (0..=TEILE).map(|q| {
            let t = q as f32 / TEILE as f32;
            [0, 1, 2].map(|k| f.knoten[s.0][k] + t * (f.knoten[s.1][k] - f.knoten[s.0][k]))
        }).collect()).collect();
        let darf = |p: V, r: f32| raum.hart(p) < -r;
        let mut dick: Vec<Vec<f32>> = a.iter().map(|a| vec![(a / std::f32::consts::PI).sqrt().max(0.5 * self.dicke); TEILE + 1]).collect();
        // Je Knoten die Stäbe, die dort enden
        let mut an = vec![Vec::new(); f.knoten.len()];
        f.staebe.iter().enumerate().for_each(|(i, s)| { an[s.0].push((i, false)); an[s.1].push((i, true)) });
        let stelle = |ende: bool, q: usize| if ende { TEILE - q } else { q };
        // Was sich an einem Knoten gegenüberliegt, läuft durch wie ein einziger Finger. Seitenäste
        // setzen dort nur an und ziehen nicht: sonst knickt der Finger, und es sieht verknotet aus
        let paare = |linien: &[Vec<V>], k: usize| -> Vec<(usize, usize, f32)> {
            let weg: Vec<V> = an[k].iter().map(|(i, e)| {
                let d = sub(linien[*i][stelle(*e, 2)], linien[*i][stelle(*e, 0)]);
                let l = dot(d, d).sqrt().max(1e-3);
                d.map(|x| x / l)
            }).collect();
            let mut aus = Vec::new();
            for x in 0..weg.len() {
                for y in 0..x {
                    let w = (-dot(weg[x], weg[y]) - 0.2).max(0.0).powi(2) * a[an[k][x].0].min(a[an[k][y].0]);
                    if w > 0.0 { aus.push((x, y, w)) }
                }
            }
            // Nichts liegt sich gegenüber: alle ziehen gleich
            if aus.is_empty() {
                for x in 0..weg.len() { for y in 0..x { aus.push((x, y, a[an[k][x].0].min(a[an[k][y].0]))) } }
            }
            aus
        };
        // Ein Schritt glätten (oder mit negativer Stärke weiten), noch ohne Rücksicht auf Hindernisse
        let schritt = |alt: &[Vec<V>], staerke: f32| -> Vec<Vec<V>> {
            let zu = |p: V, m: V| [0, 1, 2].map(|x| p[x] + staerke * (m[x] - p[x]));
            let mut neu = alt.to_vec();
            for (l, alt) in neu.iter_mut().zip(alt) {
                (1..TEILE).for_each(|q| l[q] = zu(alt[q], [0, 1, 2].map(|x| 0.5 * (alt[q - 1][x] + alt[q + 1][x]))));
            }
            for k in (am_lager..f.knoten.len()).filter(|k| !an[*k].is_empty()) {
                let (mut m, mut w) = ([0.0f32; 3], 0.0);
                for (x, y, g) in paare(alt, k) {
                    for (i, e) in [an[k][x], an[k][y]] {
                        (0..3).for_each(|c| m[c] += 0.5 * g * alt[i][stelle(e, 1)][c]);
                    }
                    w += g;
                }
                if w > 0.0 {
                    let p = zu(alt[an[k][0].0][stelle(an[k][0].1, 0)], m.map(|c| c / w));
                    an[k].iter().for_each(|(i, e)| neu[*i][stelle(*e, 0)] = p);
                }
            }
            neu
        };
        // Erst gespannt wie ein Netz, dann nur noch kleine Wellen heraus (glätten und gleich wieder weiten)
        for runde in 0..120 {
            let mut neu = schritt(&linien, 0.5);
            if runde >= 60 { neu = schritt(&neu, -0.52) }
            for (p, n) in linien.iter_mut().flatten().zip(neu.into_iter().flatten()) {
                if raum.hart(n) <= raum.hart(*p) || darf(n, 0.5 * self.dicke) { *p = n }
            }
        }
        // Die Dicke ändert sich nur langsam entlang eines durchlaufenden Fingers
        let durch: Vec<Vec<(usize, usize, f32)>> = (0..f.knoten.len()).map(|k| paare(&linien, k)).collect();
        for _ in 0..150 {
            let alt = dick.clone();
            for (l, alt) in dick.iter_mut().zip(&alt) {
                (1..TEILE).for_each(|q| l[q] = 0.5 * alt[q] + 0.25 * (alt[q - 1] + alt[q + 1]));
            }
            for (k, an) in an.iter().enumerate() {
                for (n, (i, e)) in an.iter().enumerate() {
                    // Gegenüber: gemeinsame Dicke. Ohne Gegenüber: die eigene behalten
                    let eigen = alt[*i][stelle(*e, 1)];
                    let (mut m, mut w) = (0.0, 1e-9);
                    for (x, y, g) in durch[k].iter().filter(|p| k >= am_lager && (p.0 == n || p.1 == n)) {
                        let (j, f) = an[if *x == n { *y } else { *x }];
                        m += g * alt[j][stelle(f, 1)];
                        w += g;
                    }
                    dick[*i][stelle(*e, 0)] = if w > 1e-6 { 0.5 * (eigen + m / w) } else { eigen };
                }
            }
        }
        // Auf einer Fläche stehen die Finger mit einem etwas breiteren Fuß
        for (_, an) in an.iter().enumerate().take(am_lager).filter(|(k, _)| self.lager[lager[*k]].flaeche.is_some()) {
            for (i, e) in an {
                for (q, mehr) in [(0, 1.45), (1, 1.12)] { dick[*i][stelle(*e, q)] *= mehr }
            }
        }
        let finger: Vec<(usize, usize, Vec<(V, f32)>)> = f.staebe.iter().zip(linien).zip(dick).map(|((s, l), d)| (s.0, s.1, l.into_iter().zip(d).collect())).collect();
        Some((note, finger.into_iter().map(|f| f.2).collect()))
    }

    /// Das fertige Teil aus den Fingern: keine weitere Formsuche, nur Hülle und Nachrechnen
    fn aus_fingern(&self, raum: &mut Raum, streben: f32, mut cg: usize, melden: &impl Fn(f32, &str)) -> Result<Form, String> {
        melden(0.35, &tx!("Glatte Form erzeugen", "Building the smooth shape"));
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut dazu = |p: V, r: f32| (0..3).for_each(|k| { lo[k] = lo[k].min(p[k] - r); hi[k] = hi[k].max(p[k] + r); });
        raum.finger.iter().flatten().for_each(|(p, r)| dazu(*p, *r));
        for l in &self.lager {
            let k = l.kasten();
            dazu(k.0, self.rand);
            dazu(k.1, self.rand);
        }
        for k in (0..3).filter(|k| self.gleich[*k]) {
            let w = (hi[k] - raum.mitte[k]).max(raum.mitte[k] - lo[k]);
            (lo[k], hi[k]) = (raum.mitte[k] - w, raum.mitte[k] + w);
        }
        let luft = self.dicke;
        let kasten = ([0, 1, 2].map(|k| (lo[k] - luft).max(raum.kasten.0[k])), [0, 1, 2].map(|k| (hi[k] + luft).min(raum.kasten.1[k])));
        // Volumen von Fingern und Ringen auf die gewünschte Zahl Würfel verteilen
        let auge: f32 = self.augen_volumen(raum)?.iter().sum();
        let d = sub(kasten.1, kasten.0);
        let h = ((streben + auge) * 1.6 / self.elemente as f32).cbrt().max((d[0] * d[1] * d[2] / 1_500_000.0).cbrt()).min(self.dicke / 2.5);
        raum.stege = raum.finger.iter().flat_map(|l| l.windows(2).map(|w| (w[0].0, w[1].0, 0.5 * (w[0].1 + w[1].1)))).collect();
        let nah = |p: V| raum.muss(p) < 0.9 * h;
        let b = self.stufe(raum, kasten, h, nah).map_err(|e| if e.is_empty() { tx!("Die Streben sind für diese Rechnung zu dünn. Dickere Streben oder mehr Genauigkeit wählen.", "The struts are too thin for this calculation. Choose thicker struts or a finer accuracy.") } else { e })?;
        raum.stege.clear();
        raum.luft += 0.1 * h;
        // Gemeinsame Knoten und die Mindestdicke machen das Teil schwerer oder leichter als bestellt:
        // zu schwer, dann werden die kräftigen Finger schlanker
        let mut runde = 0;
        let mut soll = raum.finger.clone();
        let (netz, lose, _, rf, voll, _) = loop {
            raum.finger = ausgleichen(&soll, VERLAUF * self.dicke);
            let teil = self.haut(raum, &b.g.r, &vec![0.0; b.g.r.anzahl()], streben)?;
            let zuviel = (teil.0.volumen() as f32 - auge) / streben;
            runde += 1;
            if runde == 3 || zuviel < 1.05 { break teil }
            let klein = zuviel.sqrt().recip().max(0.8);
            soll.iter_mut().flatten().for_each(|p| p.1 = (p.1 * klein).max(0.5 * self.dicke));
        };
        if lose > 0 {
            return Err(tx!("Mit diesen Einstellungen reißt die Form auseinander. Bitte mehr Material erlauben, dickere Streben oder eine andere Genauigkeit wählen.", "With these settings the shape falls apart. Please allow more material, or choose thicker struts or another accuracy."));
        }
        melden(0.6, &tx!("Fertige Form nachrechnen", "Checking the finished shape"));
        // Würfel zählen mit, wenn mindestens die Hälfte davon wirklich Material ist
        let mut anteil = vec![(0u32, 0u32); b.g.r.anzahl()];
        for (i, v) in voll.iter().enumerate() {
            let p = mitte_von(&rf, i);
            let z = [0, 1, 2].map(|k| ((p[k] - b.g.r.o[k]) / b.g.r.h).round().clamp(0.0, b.g.r.n[k] as f32 - 1.0) as usize);
            let a = &mut anteil[z[0] + b.g.r.n[0] * (z[1] + b.g.r.n[1] * z[2])];
            *a = (a.0 + u32::from(*v), a.1 + 1);
        }
        let da: Vec<bool> = b.g.aktiv.iter().zip(&b.g.stehen).zip(&b.g.nachbar).map(|((i, s), n)| { let a = anteil[*i as usize]; if a.1 > 0 { *n || 2 * a.0 >= a.1 } else { *s } }).collect();
        let mut loeser = Loeser::neu(b.g.r.n, &b.g.knoten, b.fest.clone());
        let mut u: Vec<U> = b.lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        let f = Formauftrag {
            fest: Vec::new(), lasten: Vec::new(), halten: Vec::new(), filter: 0.7, rand: self.rand, anteil: 0.0, dicke: self.dicke,
            gleich: self.gleich, durch: None, druck: None, elemente: 0, runden: 0, e_modul: self.e_modul,
            leer: (1e-3, 1e-3), zuviel: 0.0, exponent: (3.0, 3.0), schritte: 900, scharf: 1.0, rest: (2e-2, 8e-3), verbraucht: || 0.0, sucht: false, rund: false,
        };
        let x: Vec<f32> = da.iter().map(|d| f32::from(u8::from(*d))).collect();
        let voll_steif = f.optimieren(&b.g, &mut loeser, &b.lasten, &mut u, x.clone(), x.iter().sum(), false, &|_, _| ())?.voll;
        let werte = f.nachrechnen(&b.g, &mut loeser, &b.lasten, &mut u, &da, &mut cg);
        let zusatz = f.zusatz(&b.g, &loeser, &u, &da, self.stapel);
        Ok(Form { belastung: Belastung::neu(&b.g, &u, &da), gerissen: false, netz, verzweigt: true, lose, schritt: b.g.r.h, werte, zusatz, voll: voll_steif, cg })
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

    /// Ein Ast, der vor dem Abrunden noch woanders dranhing: der Weg über den Riss, auf beiden
    /// Seiten ein Stück in die Strebe hinein. Ohne Riss `None`.
    fn riss(&self, raum: &Raum, rf: &Raster, voll: &[bool], roh: &[bool], aeste: &[u32], ast: u32) -> Option<Vec<V>> {
        let eins = |f: &dyn Fn(usize) -> bool| -> Vec<f32> { (0..voll.len()).map(|i| f32::from(u8::from(f(i)))).collect() };
        let (fest, alt) = (eins(&|i| voll[i]), eins(&|i| voll[i] || roh[i]));
        // Die Spitze liegt am weitesten vom übrigen Teil weg
        let rest: Vec<usize> = (0..voll.len()).filter(|i| voll[*i] && aeste[*i] != ast).collect();
        let d = wege(rf.n, &fest, &rest).0;
        let spitze = (0..voll.len()).filter(|i| aeste[*i] == ast && d[*i] < f32::MAX).max_by(|a, b| d[*a].total_cmp(&d[*b]))?;
        let dick = self.dicke / rf.h;
        let (neu, frueher) = (wege(rf.n, &fest, &[spitze]).0, wege(rf.n, &alt, &[spitze]).0);
        // Früher nah, jetzt nur auf einem langen Umweg erreichbar
        let drueben = (0..voll.len()).filter(|i| voll[*i] && frueher[*i] < 4.0 * dick && neu[*i] > frueher[*i] + 4.0 * dick)
            .min_by(|a, b| frueher[*a].total_cmp(&frueher[*b]))?;
        let (da, db) = (wege(rf.n, &alt, &[drueben]).0, wege(rf.n, &fest, &[drueben]).0);
        let von = (0..voll.len()).filter(|i| neu[*i] <= dick).max_by(|a, b| da[*a].total_cmp(&da[*b]))?;
        let bis = (0..voll.len()).filter(|i| db[*i] <= dick).max_by(|a, b| frueher[*a].total_cmp(&frueher[*b]))?;
        let baum = wege(rf.n, &alt, &[von]).1;
        let mut k = bis;
        let mut weg = vec![mitte_von(rf, k)];
        while baum[k] != u32::MAX {
            k = baum[k] as usize;
            weg.push(mitte_von(rf, k));
        }
        // Glatt ziehen und vom Hindernis abrücken, damit die Strebe dort nicht angeschnitten wird
        for _ in 0..60 {
            for j in 1..weg.len().max(2) - 1 {
                weg[j] = [0, 1, 2].map(|x| 0.5 * weg[j][x] + 0.25 * (weg[j - 1][x] + weg[j + 1][x]));
            }
            for p in &mut weg {
                let zu = raum.hart(*p) + 0.5 * self.dicke;
                if zu > 0.0 {
                    let e = 0.5 * rf.h;
                    let g = [0, 1, 2].map(|x| { let (mut a, mut b) = (*p, *p); a[x] += e; b[x] -= e; raum.hart(a) - raum.hart(b) });
                    let l = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt().max(1e-6);
                    *p = [0, 1, 2].map(|x| p[x] - 0.5 * zu * g[x] / l);
                }
            }
        }
        Some(weg)
    }

    fn haut(&self, raum: &Raum, rg: &Raster, feld: &[f32], streben: f32) -> Result<(Netz, usize, f32, Raster, Vec<bool>, Vec<bool>), String> {
        raum.fuss.set(true);
        let aus = self.haut_bauen(raum, rg, feld, streben);
        raum.fuss.set(false);
        aus
    }

    fn haut_bauen(&self, raum: &Raum, rg: &Raster, feld: &[f32], streben: f32) -> Result<(Netz, usize, f32, Raster, Vec<bool>, Vec<bool>), String> {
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
        if werte.is_empty() && raum.finger.is_empty() {
            return Err(tx!("Es bleibt kein Material übrig. Bitte mehr Material erlauben.", "No material is left. Please allow more material."));
        }
        let platz = ((streben / h.powi(3)) as usize).min(werte.len().max(1) - 1);
        let grenze = if werte.is_empty() { 0.5 } else { werte.select_nth_unstable_by(platz, |a, b| b.total_cmp(a)).1.clamp(0.1, 0.7) };
        drop(werte);
        // Erst den Freiraum aus der Form schneiden, dann das Ganze weichzeichnen: so enden die
        // Ränder rund, statt messerdünn auszulaufen. Danach kommen die Augen genau hinein.
        let weit = 2.0 * rg.h;
        let mut rund: Vec<f32> = if raum.finger.is_empty() { Vec::new() } else {
            let mut d = finger_feld(&rf, &raum.finger, VERLAUF * self.dicke, weit);
            d.iter_mut().enumerate().for_each(|(i, d)| *d = d.max(raum.frei(ort(i))).clamp(-weit, weit));
            d
        };
        if rund.is_empty() { rund = (0..rf.anzahl()).map(|i| {
            let p = ort(i);
            ((grenze - weich(rg, feld, p)) * 3.0 * rg.h).max(raum.frei(p)).clamp(-weit, weit)
        }).collect(); }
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
            let beruehrt = |s: &(f64, V, V), l: &Lager| {
                let k = l.kasten();
                if l.flaeche.is_some() { return (0..3).all(|a| s.1[a] <= k.1[a] + 0.3 * h && k.0[a] <= s.2[a] + 0.3 * h) }
                in_kasten(s, [0, 1, 2].map(|a| 0.5 * (k.0[a] + k.1[a])))
            };
            let ja: Vec<bool> = s.iter().map(|s| s.0 > 0.0 && self.lager.iter().any(|l| beruehrt(s, l))).collect();
            // Ein Rest, der nur an einer einzigen Fläche klebt, verbindet nichts
            let ja: Vec<bool> = s.iter().zip(ja).map(|(s, j)| {
                let an: Vec<&Lager> = self.lager.iter().filter(|l| beruehrt(s, l)).collect();
                j && (an.len() > 1 || an[0].flaeche.is_none())
            }).collect();
            zahl.set(ja.iter().filter(|x| **x).count());
            // Zwischen Flächen dürfen einzelne Streben stehen: zusammen hält sie der Körper mit der
            // Fläche. Gezählt werden deshalb die Gruppen, die auch so nicht zusammenhängen
            if self.lager.iter().any(|l| l.flaeche.is_some()) {
                let mut gruppe: Vec<usize> = (0..self.lager.len()).map(|i| raum.selber[i]).collect();
                for s in s.iter().zip(&ja).filter(|x| *x.1).map(|x| x.0) {
                    let an: Vec<usize> = (0..self.lager.len()).filter(|i| beruehrt(s, &self.lager[*i])).map(|i| gruppe[i]).collect();
                    gruppe.iter_mut().filter(|g| an.contains(g)).for_each(|g| *g = an[0]);
                }
                gruppe.sort_unstable();
                gruppe.dedup();
                zahl.set(gruppe.len());
            }
            s.iter().zip(&ja).map(|(x, j)| *j || x.0 < 0.0 && s.iter().zip(&ja).any(|(y, k)| *k && in_kasten(y, x.1) && in_kasten(y, x.2))).collect()
        });
        let mut lose = zahl.get().max(1) - 1;
        // Kommt an jeder Fläche wirklich etwas an?
        lose += self.lager.iter().filter_map(|l| l.flaeche.as_ref()).filter(|f| !netz.p.iter().any(|p| f.bis_kasten(*p) < 0.3 * h && f.abstand(*p, h) < 0.3 * h)).count();
        genau.verteilen(&mut netz);
        if netz.d.is_empty() {
            return Err(tx!("Es bleibt kein Material übrig. Bitte mehr Material erlauben.", "No material is left. Please allow more material."));
        }
        // Die fertige Form als Würfel, für die Suche nach Enden im Leeren
        let voll = (0..hart.len()).map(|i| hart[i] < 0.0 && stoff(ort(i)) < 0.0).collect();
        // Und dieselbe Form vor dem Abrunden: daran sieht man, was dabei abgerissen ist
        let roh = (0..hart.len()).map(|i| hart[i] < 0.0 && { let p = ort(i); weich(rg, feld, p) > grenze || raum.muss(p) < 0.0 }).collect();
        Ok((netz, lose, grenze, rf, voll, roh))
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
            self.raum.a.lager[i].flaeche.is_none() && self.raum.auge(i, *p).abs() < eng && self.raum.a.lager[i].rund.as_ref().is_none_or(|z| (z.lage(*p).1 - z.l).abs() < eng)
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
        Lager { name: name.into(), netz: quader([0, 1, 2].map(|k| m[k] - w[k]), [0, 1, 2].map(|k| m[k] + w[k])), rund: Some(Zylinder { m, a, l, r }), flaeche: None }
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
            menge: Menge::Streben(1.0), zugang: true, eben: true, gleich: [false; 3], platz: 0.0, elemente: 18_000, runden: 30, e_modul: 2800.0, stapel: None, verzweigt: false,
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
        let mut a = a;
        a.naehte_schliessen();
        let a = &Auftrag { verzweigt: a.verzweigt || std::env::var("GW_V").is_ok(), elemente: von("GW_N", a.elemente), runden: von("GW_RUNDEN", a.runden), ..a };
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
            if let Some(q) = &l.flaeche {
                // Kontakt genau auf der Fläche, nichts neben oder im Körper
                let Some((n, t)) = q.eben else { continue };
                assert!(f.netz.p.iter().filter(|p| (dot(n, **p) - t).abs() < 0.02 && q.abstand(**p, 1.0) < 0.05).count() > 20, "Fläche {i} ohne Kontakt");
                assert!(f.netz.p.iter().all(|p| dot(n, *p) - t > -0.05), "Fläche {i}: Material dahinter");
                let drueber = f.netz.p.iter().map(|p| q.ueber(*p, 0.7 * a.dicke)).fold(f32::MIN, f32::max);
                assert!(drueber < 0.1, "Fläche {i}: steht {drueber} über");
                continue;
            }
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

    /// Zwei Platten: gewählt sind nur die beiden Flächen, die sich ansehen
    fn platten(verzweigt: bool, was: &str) {
        let von = |n: &str, sonst: f32| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst);
        let b = von("GW_B", 20.0);
        let platte = |name: &str, z: f32, oben: f32| {
            let netz = quader([0.0, 0.0, z], [b, b, z + 2.0]);
            let wahl: Vec<usize> = (0..netz.d.len()).filter(|i| netz.normale(*i)[2] * oben > 0.9).collect();
            let flaeche = Some(Flaeche::neu(&netz, &wahl));
            Lager { name: name.into(), netz, rund: None, flaeche }
        };
        let mut a = schwinge();
        a.hindernisse.clear();
        a.lager = vec![platte("unten", 0.0, 1.0), platte("oben", 40.0, -1.0)];
        a = Auftrag { fest: vec![0], lasten: vec![(vec![1], [100.0, 0.0, 0.0]), (vec![1], [0.0, 100.0, 0.0]), (vec![1], [0.0, 0.0, 100.0])], gleich: [true, true, false],
            rand: 4.0, dicke: von("GW_D", 6.0), menge: Menge::Streben(von("GW_M", 1.0)), elemente: 14_000, runden: 20, verzweigt, ..a };
        assert!(pruefen(a, was).verzweigt == verzweigt || std::env::var("GW_V").is_ok());
    }

    /// Viertelzylinder als Füße, gewählt ist nur der Bogen: an den Schnittflächen, oben und unten
    /// darf nichts liegen
    fn viertel(verzweigt: bool, was: &str) {
        let von = |n: &str, sonst: f32| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst);
        let (rad, hoch, n) = (von("GW_R", 5.0), von("GW_HO", 10.0), von("GW_ECKEN", 12.0) as u32);
        let winkel = von("GW_WINKEL", 90.0).to_radians();
        // Bogen zeigt zur Mitte des Tisches
        let fuss = |i: usize| {
            let (x, y) = ([20.0f32, 20.0, -20.0, -20.0][i], [20.0f32, -20.0, -20.0, 20.0][i]);
            let start = (-y).atan2(-x) - 0.5 * winkel;
            let mut netz = Netz::default();
            for z in [0.0, hoch] {
                netz.p.push([x, y, z]);
                for k in 0..=n {
                    let w = start + winkel * k as f32 / n as f32;
                    netz.p.push([x + rad * w.cos(), y + rad * w.sin(), z]);
                }
            }
            let o = n + 2;
            for k in 1..=n { netz.d.extend([[0, k + 1, k], [o, o + k, o + k + 1], [k, k + 1, o + k + 1], [k, o + k + 1, o + k]]); }
            netz.d.extend([[0, 1, o + 1], [0, o + 1, o], [n + 1, 0, o], [n + 1, o, o + n + 1]]);
            assert!(netz.geschlossen() && netz.volumen() > 0.0);
            let bogen = |i: &usize| { let m = netz.mitte(*i); (m[2] > 0.1 && m[2] < hoch - 0.1) && (m[0] - x).hypot(m[1] - y) > 0.9 * rad };
            let wahl: Vec<usize> = (0..netz.d.len()).filter(bogen).collect();
            assert!(wahl.len() == 2 * n as usize);
            Lager { name: format!("fuss{i}"), flaeche: Some(Flaeche::neu(&netz, &wahl)), netz, rund: None }
        };
        let mut a = schwinge();
        a.hindernisse.clear();
        a.lager = (0..4).map(fuss).collect();
        if verzweigt {
            // Ein Bogen besteht aus zwei Flächen
            let n = &a.lager[3];
            let wahl: Vec<usize> = (0..n.netz.d.len()).filter(|i| n.flaeche.as_ref().unwrap().t.iter().any(|t| t.0 == n.netz.ecken(*i))).collect();
            let teil: Vec<Lager> = wahl.chunks(wahl.len() / 3).fold(vec![Vec::new(), Vec::new()], |mut a, c| { let k = usize::from(!a[0].is_empty()); a[k].extend(c.to_vec()); a })
                .iter().map(|w| Lager { name: n.name.clone(), flaeche: Some(Flaeche::neu(&n.netz, w)), netz: n.netz.clone(), rund: None }).collect();
            a.lager.splice(3..4, teil);
        }
        let zahl = a.lager.len();
        let netz = quader([-8.0, -8.0, 40.0], [8.0, 8.0, 42.0]);
        let wahl: Vec<usize> = (0..netz.d.len()).filter(|i| netz.normale(*i)[2] < -0.9).collect();
        a.lager.push(Lager { name: "oben".into(), flaeche: Some(Flaeche::neu(&netz, &wahl)), netz, rund: None });
        a = Auftrag { fest: (0..zahl).collect(), lasten: vec![(vec![zahl], [50.0, 0.0, 0.0]), (vec![zahl], [0.0, 50.0, 0.0]), (vec![zahl], [0.0, 0.0, 50.0])], gleich: [true, true, false],
            rand: 4.0, dicke: von("GW_D", 4.0), menge: Menge::Streben(von("GW_M", 1.0)), elemente: 14_000, runden: 20, verzweigt, ..a };
        let orte = a.lager.clone();
        let f = pruefen(a, was);
        for (i, l) in orte.iter().enumerate().take(3) {
            let q = l.flaeche.as_ref().unwrap();
            let auf = f.netz.p.iter().filter(|p| q.abstand(**p, 1.0) < 0.05).count();
            // Dicht am Fuß, aber hinter dem Bogen, an den Schnittflächen, oben oder unten
            let alles = Flaeche::neu(&l.netz, &(0..l.netz.d.len()).collect::<Vec<_>>());
            let hinten = |p: &V| { let (n, o) = q.naechster(*p); -dot(sub(*p, n), o) };
            let falsch = f.netz.p.iter().filter(|p| alles.abstand(**p, 9.0) < 0.35 * von("GW_D", 4.0) && hinten(p) > 0.1).count();
            let weit = f.netz.p.iter().filter(|p| alles.abstand(**p, 9.0) < von("GW_D", 4.0)).map(hinten).fold(0.0, f32::max);
            print!("greift herum {weit:.2} mm, ");
            println!("cm3 fuss {i}: auf der Fläche {auf}, daneben {falsch}");
            assert!(auf > 20 && falsch == 0);
        }
    }

    #[test]
    fn viertel_nur_am_bogen() { viertel(false, "viertel"); }

    #[test]
    fn viertel_verzweigt() { viertel(true, "viertelast"); }

    #[test]
    fn flaechen_verbinden() { platten(false, "flaechen"); }

    #[test]
    fn flaechen_verzweigt() { platten(true, "aeste"); }

    #[test]
    fn stummel_werden_gefunden() {
        let n = [60, 30, 12];
        let mut stoff = vec![false; n[0] * n[1] * n[2]];
        let mut lager = Vec::new();
        for z in 3..8 {
            for x in 2..58 {
                for y in 3..8 {
                    let i = x + n[0] * (y + n[1] * z);
                    stoff[i] = true;
                    if x < 5 || x > 54 { lager.push(i) }
                }
            }
            // Stummel mitten am Stab, 14 Würfel lang
            for y in 8..22 { for x in 20..25 { stoff[x + n[0] * (y + n[1] * z)] = true } }
        }
        let weg: Vec<bool> = blindenden(n, &stoff, &lager, 4.0).into_iter().map(|a| a > 0).collect();
        let zahl = weg.iter().filter(|w| **w).count();
        assert!((200..=350).contains(&zahl), "{zahl}");
        assert!((0..stoff.len()).all(|i| !weg[i] || i / n[0] % n[1] > 6));
        assert!(!blindenden(n, &stoff, &lager, 20.0).iter().any(|a| *a > 0));
    }

    /// Strebe vom großen Rahmenlager zu einem kleinen Lager dicht am Rad: keine Stäbe, die vor
    /// dem kleinen Lager im Leeren enden.
    #[test]
    fn strebe_kommt_am_kleinen_lager_an() {
        let mut a = schwinge();
        let x = [1.0, 0.0, 0.0];
        a.lager = vec![bolzen("gross", [0.0, -50.0, 30.0], x, 30.0, 14.142), bolzen("klein", [0.0, 30.0, 120.0], x, 7.5, 5.0)];
        // Rad: Achse längs X bei Y = 130, außen rund
        let (mut p, mut d) = (vec![[-30.0, 130.0, 0.0], [30.0, 130.0, 0.0]], Vec::new());
        let (n, m) = (24u32, 72u32);
        for i in 0..=n {
            let t = std::f32::consts::PI * (i as f32 / n as f32 - 0.5);
            for j in 0..m {
                let w = std::f32::consts::TAU * j as f32 / m as f32;
                let r = 100.0 + 30.0 * t.cos();
                p.push([30.0 * t.sin(), 130.0 + r * w.cos(), r * w.sin()]);
            }
        }
        let q = |i: u32, j: u32| 2 + i * m + j % m;
        for j in 0..m {
            d.push([0, q(0, j + 1), q(0, j)]);
            d.push([1, q(n, j), q(n, j + 1)]);
            for i in 0..n {
                d.push([q(i, j), q(i, j + 1), q(i + 1, j + 1)]);
                d.push([q(i, j), q(i + 1, j + 1), q(i + 1, j)]);
            }
        }
        let mut rad = Netz { p, d };
        if rad.volumen() < 0.0 { rad.umdrehen(); }
        assert!((rad.volumen() / 2_886_317.0 - 1.0).abs() < 0.02, "{}", rad.volumen());
        a.hindernisse = vec![rad];
        let k = 346.0;
        let von = |n: &str, sonst: f32| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst);
        a = Auftrag { fest: vec![0], lasten: vec![(vec![1], [k, 0.0, 0.0]), (vec![1], [0.0, k, 0.0]), (vec![1], [0.0, 0.0, k])],
            abstand: 3.0, rand: 4.0, dicke: von("GW_D", 6.0), menge: Menge::Streben(von("GW_M", 1.0)), gleich: [von("GW_G", 1.0) > 0.0, false, false], elemente: 14_000, runden: 20, ..a };
        if von("GW_GANZ", 0.0) > 0.0 {
            // Dazu die beiden Lager am Rad: die ganze Schwinge
            a.lager.extend([45.0, -45.0].map(|p| bolzen("rad", [p, 130.0, 0.0], x, 10.0, 10.0)));
            a.fest = vec![0, 1];
            let k = 173.0;
            a.lasten = [[k, 0.0, 0.0], [0.0, k, 0.0], [0.0, 0.0, k]].map(|k| (vec![2, 3], k)).to_vec();
        }
        pruefen(a, "strebe");
    }

    /// Halterung wie das bekannte Triebwerksteil: vier Füße, zwei Laschen
    #[test]
    fn halterung_mit_symmetrie() {
        halterung(false);
    }

    /// „Verzweigte Streben“: muss wirklich klappen und nicht nur auf die normale Form ausweichen
    #[test]
    fn halterung_verzweigt() {
        halterung(true);
    }

    fn halterung(verzweigt: bool) {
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
        a.verzweigt |= verzweigt;
        let f = pruefen(a, "halter");
        assert!(f.verzweigt || !verzweigt);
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
