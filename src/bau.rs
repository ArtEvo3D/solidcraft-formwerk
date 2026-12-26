//! Setzt Bauteil, Außenhaut und Gitter zusammen.

use crate::gitter::{Gitter, V};
use crate::kern::{Genau, Netz, Raster, Stelle, dot, punkt_dreieck, sub};
use std::collections::HashMap;

pub enum Haut {
    /// Außenfläche bleibt genau wie im Original, das Gitter steckt innen.
    Geschlossen(f32),
    /// Haut überall außer auf diesen Dreiecken.
    Offen(f32, Vec<usize>),
    Keine,
}

pub enum Verlauf {
    Kein,
    /// Am Rand dick, zur Mitte hin dünner.
    Rand,
    /// Entlang einer Achse; `true` = dick am unteren Ende.
    Achse(usize, bool),
    /// Dick nahe diesen Dreiecken.
    Flaechen(Vec<usize>),
}

pub struct Auftrag {
    pub gitter: Gitter,
    pub staerke: f32,
    pub staerke_dick: f32,
    pub verlauf: Verlauf,
    pub reichweite: f32,
    pub haut: Haut,
}

/// So viele Rasterpunkte passen sicher in den Speicher, den SolidCraft einem Plugin gibt.
pub const PUNKTE: usize = 7_000_000;
pub const DREIECKE: usize = 3_000_000;

pub struct Ergebnis {
    pub netz: Netz,
    pub schritt: f32,
    /// Lose Stücke, die übrig geblieben sind (0 = alles hängt zusammen).
    pub lose: usize,
}

pub struct Felder {
    pub r: Raster,
    /// Abstand zur Oberfläche, innen negativ
    pub tiefe: Vec<f32>,
    /// Nächstes Dreieck des Bauteils
    pub wer: Vec<u16>,
    /// Abstand zu den Flächen mit Haut (leer: wie `tiefe`)
    pub haut: Vec<f32>,
    /// Abstand zu den verstärkten Flächen
    pub dick: Vec<f32>,
}

impl Auftrag {
    fn duenn(&self) -> f32 {
        if matches!(self.verlauf, Verlauf::Kein) { self.staerke } else { self.staerke.min(self.staerke_dick) }
    }

    /// Passende Rasterweite, oder ein Grund, warum es nicht geht.
    pub fn schritt(&self, teil: &Netz, fein: f32, punkte: usize) -> Result<f32, String> {
        let mut h = (self.gitter.zelle / (10.0 * fein)).min(self.duenn() / (1.5 * fein));
        while Raster::um(teil.kasten(), h).anzahl() > punkte {
            h *= 1.03;
        }
        self.pruefen(h).map(|_| h)
    }

    fn pruefen(&self, h: f32) -> Result<(), String> {
        // Dünner als ein Rasterschritt bekäme die Wand Löcher
        if self.duenn() < 1.1 * h {
            return Err(tx!("Für dieses große Bauteil ist die Wand zu dünn: mindestens {:.1} mm nehmen (oder eine größere Zelle).", "The wall is too thin for a part this large: use at least {:.1} mm (or a larger cell).",
                (1.1 * h * 10.0).ceil() / 10.0
            ));
        }
        Ok(())
    }

    fn felder(&self, teil: &Netz, h: f32) -> Felder {
        let r = Raster::um(teil.kasten(), h);
        let waehlen = |f: &dyn Fn(usize) -> bool| -> Vec<[V; 3]> {
            (0..teil.d.len()).filter(|i| f(*i)).map(|i| teil.ecken(i)).collect()
        };
        let (mut tiefe, wer) = r.abstand(&waehlen(&|_| true));
        r.vorzeichen(teil, &mut tiefe);
        let haut = match &self.haut {
            Haut::Offen(_, offen) => r.abstand(&waehlen(&|i| offen.binary_search(&i).is_err())).0,
            _ => Vec::new(),
        };
        let dick = match &self.verlauf {
            Verlauf::Flaechen(f) => r.abstand(&waehlen(&|i| f.binary_search(&i).is_ok())).0,
            _ => Vec::new(),
        };
        Felder { r, tiefe, wer, haut, dick }
    }

    fn dicke(&self, p: V, tiefe: f32, dick: f32, kasten: &(V, V)) -> f32 {
        let d = match self.verlauf {
            Verlauf::Kein => return self.staerke,
            Verlauf::Rand => -tiefe,
            Verlauf::Flaechen(_) => dick,
            Verlauf::Achse(a, unten) => if unten { p[a] - kasten.0[a] } else { kasten.1[a] - p[a] },
        };
        let s = (1.0 - d / self.reichweite).clamp(0.0, 1.0);
        let s = s * s * (3.0 - 2.0 * s);
        self.staerke + (self.staerke_dick - self.staerke) * s
    }

    /// Feld des fertigen Teils an einem Punkt im Bauteil: negativ = Material.
    fn material(&self, p: V, tiefe: f32, haut: f32, dick: f32, kasten: &(V, V)) -> f32 {
        let s = match self.haut {
            Haut::Geschlossen(h) => -tiefe - h,
            Haut::Offen(h, _) => haut - h,
            Haut::Keine => f32::MAX,
        };
        // Tief in der Haut braucht es das Gitter nicht
        if s < -2.0 * self.staerke_dick.max(self.staerke) {
            return s;
        }
        s.min(self.gitter.abstand(p) - 0.5 * self.dicke(p, tiefe, dick, kasten))
    }

    pub fn bauen(&self, teil: &Netz, mut h: f32, melden: impl Fn(f32, &str)) -> Result<Ergebnis, String> {
        let kasten = teil.kasten();
        let innen = matches!(self.haut, Haut::Geschlossen(_));
        loop {
            self.pruefen(h)?;
            melden(0.1, &tx!("Abstände im Bauteil messen", "Measuring distances in the part"));
            let f = self.felder(teil, h);
            melden(0.4, &tx!("Gitter rechnen", "Computing the lattice"));
            let (r, nx, lage) = (f.r, f.r.n[0], f.r.n[0] * f.r.n[1]);
            let stoff = |p: V, t: f32, haut: f32, dick: f32| self.material(p, t, haut, dick, &kasten);
            let fein = Fein { stoff: &stoff, teil, f: &f };
            let genau: Option<&dyn Genau> = if innen { None } else { Some(&fein) };
            let netz = r.oberflaeche(|k, s| {
                for (z, w) in s.iter_mut().enumerate() {
                    let i = z + k * lage;
                    let t = f.tiefe[i];
                    // Weit draußen ist nichts zu tun
                    if t > 1.8 * h {
                        *w = t;
                        continue;
                    }
                    let lesen = |v: &Vec<f32>| if v.is_empty() { 0.0 } else { v[i] };
                    let m = self.material(r.ort(z % nx, z / nx, k), t, lesen(&f.haut), lesen(&f.dick), &kasten);
                    // Geschlossen: nur die Hohlräume als Körper rechnen
                    *w = if innen { -m } else { t.max(m) };
                }
            }, DREIECKE, genau);
            drop(f);
            let Some(mut netz) = netz else {
                h *= 1.2;
                continue;
            };
            melden(0.8, &tx!("Netz zusammensetzen", "Assembling the mesh"));
            let mut lose = 0;
            if innen {
                // Winzige Bläschen und frei schwebende Krümel weglassen
                let klein = f64::from(h).powi(3) * 8.0;
                netz.schalen_filtern(|s| s.iter().map(|x| x.0 > klein).collect());
                if netz.d.is_empty() {
                    return Err(tx!("Zwischen Haut und Gitterwänden bleibt kein Hohlraum. Größere Zelle oder dünnere Haut wählen.", "No cavity is left between skin and lattice walls. Use a larger cell or a thinner skin."));
                }
                netz.umdrehen();
                let mut ganz = teil.clone();
                ganz.anhaengen(netz);
                netz = ganz;
            } else {
                lose = kruemel(&mut netz, 0.15);
                if netz.d.is_empty() {
                    return Err(tx!("Es bleibt kein Material übrig. Kleinere Zelle oder dickere Wände wählen.", "No material is left. Use a smaller cell or thicker walls."));
                }
            }
            return Ok(Ergebnis { netz, schritt: h, lose });
        }
    }

    /// Schnitt durch das fertige Teil auf der Ebene `achse` = `hoehe`: Umrisse des Materials
    /// in den Koordinaten (achse+1, achse+2).
    pub fn schnitt(&self, teil: &Netz, achse: usize, hoehe: f32) -> Vec<Vec<[f32; 2]>> {
        let kasten = teil.kasten();
        let maesse = [0, 1, 2].map(|k| kasten.1[k] - kasten.0[k]);
        let f = self.felder(teil, (maesse[0] * maesse[1] * maesse[2] / 150_000.0).cbrt().max(0.2));
        let (u, v) = ((achse + 1) % 3, (achse + 2) % 3);
        let h = (maesse[u].max(maesse[v]) / 260.0).max(self.duenn() / 4.0).min(self.duenn() / 1.2);
        let n = [u, v].map(|k| ((maesse[k] / h) as usize + 4).min(700));
        let o = [kasten.0[u] - 1.37 * h, kasten.0[v] - 1.41 * h];
        let mut feld = vec![1.0f32; n[0] * n[1]];
        for j in 1..n[1] - 1 {
            for i in 1..n[0] - 1 {
                let mut p = [0.0; 3];
                (p[achse], p[u], p[v]) = (hoehe, o[0] + i as f32 * h, o[1] + j as f32 * h);
                let t = f.r.lesen(&f.tiefe, p);
                if t > h {
                    continue;
                }
                let lesen = |x: &Vec<f32>| if x.is_empty() { 0.0 } else { f.r.lesen(x, p) };
                feld[i + n[0] * j] = t.max(self.material(p, t, lesen(&f.haut), lesen(&f.dick), &kasten));
            }
        }
        umrisse(&feld, n, o, h)
    }
}

/// Angeschnittene Streben ohne Verbindung zum Rest fallen weg, wenn sie kleiner sind als
/// `anteil` des größten Stücks. Liefert, wie viele lose Stücke trotzdem übrig bleiben.
pub fn kruemel(netz: &mut Netz, anteil: f64) -> usize {
    let zahl = std::cell::Cell::new(0);
    netz.schalen_filtern(|s| {
        let gross = s.iter().map(|x| x.0).fold(0.0, f64::max);
        let ja: Vec<bool> = s.iter().map(|x| x.0 > anteil * gross).collect();
        zahl.set(ja.iter().filter(|x| **x).count());
        // Hohlräume bleiben, außer sie gehören zu einem weggelassenen Krümel
        s.iter().zip(&ja).map(|(x, j)| *j || x.0 < 0.0 && !s.iter().zip(&ja).any(|(y, k)| {
            !k && y.0 > 0.0 && (0..3).all(|a| y.1[a] <= x.1[a] && y.2[a] >= x.2[a])
        })).collect()
    });
    zahl.get().max(1) - 1
}

/// Rechnet mit den echten Dreiecken des Bauteils statt mit den Rasterwerten.
pub struct Fein<'a> {
    /// Feld des Materials an (Ort, Tiefe, Abstand Haut, Abstand Verstärkung), negativ = da
    pub stoff: &'a dyn Fn(V, f32, f32, f32) -> f32,
    pub teil: &'a Netz,
    pub f: &'a Felder,
}

impl Fein<'_> {
    /// Abstand zum Bauteil (innen negativ) und die Normale dort, unter den Dreiecken `nah`.
    fn bauteil(&self, nah: &[u16], p: V) -> (f32, V) {
        let mut b = (f32::MAX, 0.0f32, [0.0; 3]);
        for w in nah {
            let t = self.teil.ecken(*w as usize);
            let n = self.teil.normale(*w as usize);
            let e = (punkt_dreieck(p, &t).sqrt(), dot(sub(p, t[0]), n), n);
            // An gemeinsamen Kanten entscheidet die Fläche, von der der Punkt weiter weg liegt
            if e.0 < b.0 - 1e-4 || (e.0 - b.0).abs() <= 1e-4 && e.1.abs() > b.1.abs() {
                b = e;
            }
        }
        (b.0.copysign(b.1), b.2)
    }
}

impl Genau for Fein<'_> {
    fn hinein(&self, nr: usize, mut p: V) -> Option<V> {
        let (nx, lage) = (self.f.r.n[0], self.f.r.n[0] * self.f.r.n[1]);
        let nah: [u16; 8] = std::array::from_fn(|c| self.f.wer[nr + (c & 1) + nx * (c >> 1 & 1) + lage * (c >> 2)]);
        let start = p;
        for _ in 0..6 {
            let (d, n) = self.bauteil(&nah, p);
            if d <= 0.005 {
                let w = sub(p, start);
                return (dot(w, w) < (0.2 * self.f.r.h).powi(2)).then_some(p);
            }
            p = [0, 1, 2].map(|k| p[k] - d * n[k]);
        }
        None
    }

    fn stelle(&self, nr: (usize, usize), ort: (V, V), a_drin: bool) -> Stelle {
        // Tief im Bauteil gibt es keine Kanten nachzuziehen, da genügt der Rasterwert
        let (ta, tb) = (self.f.tiefe[nr.0], self.f.tiefe[nr.1]);
        if ta.max(tb) < -2.0 * self.f.r.h {
            let wert = |i: usize, p: V, t: f32| {
                let l = |v: &Vec<f32>| if v.is_empty() { 0.0 } else { v[i] };
                (self.stoff)(p, t, l(&self.f.haut), l(&self.f.dick))
            };
            let (a, b) = (wert(nr.0, ort.0, ta), wert(nr.1, ort.1, tb));
            // Beide genau auf der Grenze (überall gleich dicke Formen): Mitte statt 0 / 0
            let s = if a == b { 0.5 } else { (a / (a - b)).clamp(0.01, 0.99) };
            let p = [0, 1, 2].map(|k| ort.0[k] + (ort.1[k] - ort.0[k]) * s);
            return Stelle { p, n: [0.0; 3], teil: false };
        }
        let nah = [self.f.wer[nr.0], self.f.wer[nr.1]];
        let lesen = |v: &Vec<f32>, p: V| if v.is_empty() { 0.0 } else { self.f.r.lesen(v, p) };
        let gitter = |p: V, t: f32| (self.stoff)(p, t, lesen(&self.f.haut, p), lesen(&self.f.dick, p));
        let auf = |s: f32| [0, 1, 2].map(|k| ort.0[k] + (ort.1[k] - ort.0[k]) * s);
        let (mut u, mut o) = (0.0, 1.0);
        for _ in 0..12 {
            let m = 0.5 * (u + o);
            let p = auf(m);
            let t = self.bauteil(&nah, p).0;
            if (t.max(gitter(p, t)) < 0.0) == a_drin { u = m } else { o = m }
        }
        let p = auf((0.5 * (u + o)).clamp(0.01, 0.99));
        let (t, n) = self.bauteil(&nah, p);
        if t >= gitter(p, t) {
            return Stelle { p, n, teil: true };
        }
        let e = 0.05 * self.f.r.h;
        let g = [0, 1, 2].map(|k| {
            let (mut a, mut b) = (p, p);
            a[k] += e;
            b[k] -= e;
            gitter(a, t) - gitter(b, t)
        });
        let l = dot(g, g).sqrt().max(1e-12);
        Stelle { p, n: g.map(|x| x / l), teil: false }
    }
}

/// Höhenlinien bei 0 als geschlossene, vereinfachte Linienzüge.
fn umrisse(f: &[f32], n: [usize; 2], o: [f32; 2], h: f32) -> Vec<Vec<[f32; 2]>> {
    let mut weiter: HashMap<usize, usize> = HashMap::new();
    for j in 0..n[1] - 1 {
        for i in 0..n[0] - 1 {
            let z = i + n[0] * j;
            let ecke = [z, z + 1, z + 1 + n[0], z + n[0]];
            // Kante 2z: nach rechts, 2z+1: nach oben
            let kante = [2 * z, 2 * (z + 1) + 1, 2 * (z + n[0]), 2 * z + 1];
            let drin = ecke.map(|e| f[e] < 0.0);
            for a in 0..4 {
                if drin[a] && !drin[(a + 1) % 4] {
                    let mut b = a;
                    while drin[(b + 3) % 4] {
                        b = (b + 3) % 4;
                    }
                    weiter.insert(kante[a], kante[(b + 3) % 4]);
                }
            }
        }
    }
    let punkt = |k: usize| {
        let (z, hoch) = (k / 2, k % 2);
        let (a, b) = (f[z], f[if hoch == 1 { z + n[0] } else { z + 1 }]);
        let s = (a / (a - b)).clamp(0.02, 0.98);
        let mut p = [o[0] + (z % n[0]) as f32 * h, o[1] + (z / n[0]) as f32 * h];
        p[hoch] += s * h;
        p
    };
    let mut starts: Vec<usize> = weiter.keys().copied().collect();
    starts.sort_unstable();
    let mut ringe = Vec::new();
    for s in starts {
        let mut ring = Vec::new();
        let mut k = s;
        while let Some(w) = weiter.remove(&k) {
            ring.push(punkt(k));
            k = w;
        }
        if ring.len() > 3 {
            ringe.push(ring);
        }
    }
    let mut tol = 0.3 * h;
    loop {
        let aus: Vec<Vec<[f32; 2]>> = ringe.iter().map(|r| vereinfachen(r, tol))
            .filter(|r| r.len() > 2 && flaeche(r).abs() > 6.0 * h * h).collect();
        if aus.iter().map(Vec::len).sum::<usize>() < 2500 || tol > 6.0 * h {
            return aus;
        }
        tol *= 1.5;
    }
}

pub fn flaeche(r: &[[f32; 2]]) -> f32 {
    (0..r.len()).map(|i| {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        (a[0] * b[1] - a[1] * b[0]) / 2.0
    }).sum()
}

fn vereinfachen(r: &[[f32; 2]], tol: f32) -> Vec<[f32; 2]> {
    fn teil(p: &[[f32; 2]], tol: f32, aus: &mut Vec<[f32; 2]>) {
        let (a, b) = (p[0], p[p.len() - 1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]).max(1e-9);
        let fern = (1..p.len() - 1)
            .map(|i| (i, ((p[i][0] - a[0]) * d[1] - (p[i][1] - a[1]) * d[0]).abs() / l))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        match fern {
            Some((i, w)) if w > tol => {
                teil(&p[..=i], tol, aus);
                teil(&p[i..], tol, aus);
            }
            _ => aus.push(a),
        }
    }
    // An zwei weit entfernten Punkten auftrennen
    let m = (0..r.len()).max_by(|a, b| {
        let w = |i: usize| (r[i][0] - r[0][0]).hypot(r[i][1] - r[0][1]);
        w(*a).total_cmp(&w(*b))
    }).unwrap_or(0);
    let mut aus = Vec::new();
    if m > 0 {
        teil(&r[..=m], tol, &mut aus);
        let mut rest = r[m..].to_vec();
        rest.push(r[0]);
        teil(&rest, tol, &mut aus);
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitter::Art;
    use crate::kern::tests::quader;

    fn auftrag(art: Art, haut: Haut) -> Auftrag {
        Auftrag {
            gitter: Gitter { art, zelle: 8.0, achse: 2, mitte: [15.0, 10.0, 8.0], startwert: 1 },
            staerke: 1.2, staerke_dick: 2.4, verlauf: Verlauf::Kein, reichweite: 8.0, haut,
        }
    }
    const ARTEN: [Art; 9] = [Art::Gyroid, Art::Diamant, Art::SchwarzP, Art::Waben, Art::Wuerfel, Art::Raumdiagonal, Art::Oktett, Art::Voronoi, Art::Schaum];

    fn oben(n: &Netz) -> Vec<usize> { (0..n.d.len()).filter(|i| n.mitte(*i)[2] > 15.99).collect() }

    #[test]
    fn alle_arten_dicht_und_leichter() {
        let teil = quader([0.0; 3], [30.0, 20.0, 16.0]);
        for art in ARTEN {
            for haut in [Haut::Geschlossen(1.5), Haut::Offen(1.5, oben(&teil)), Haut::Keine] {
                let a = auftrag(art, haut);
                let h = a.schritt(&teil, 1.0, PUNKTE).unwrap();
                let e = a.bauen(&teil, h, |_, _| ()).unwrap();
                let v = e.netz.volumen() / teil.volumen();
                println!("{art:?} h={h:.2} {} Dreiecke, {:.0} %, lose {}", e.netz.d.len(), v * 100.0, e.lose);
                assert!(e.netz.geschlossen(), "{art:?} undicht");
                assert!(v > 0.02 && v < 0.8, "{art:?} {v}");
                assert_eq!(e.lose, 0, "{art:?}");
                let (lo, hi) = e.netz.kasten();
                let (a, b) = teil.kasten();
                assert!((0..3).all(|k| lo[k] > a[k] - 0.02 && hi[k] < b[k] + 0.02), "{art:?} {lo:?} {hi:?}");
            }
        }
    }

    /// Wanddicke der Waben gegen die Rechnung: Anteil = 1 - (1 - t/Schlüsselweite)²
    #[test]
    fn wabenanteil_stimmt() {
        let teil = quader([0.0; 3], [80.0, 80.0, 10.0]);
        let a = auftrag(Art::Waben, Haut::Keine);
        let e = a.bauen(&teil, 0.4, |_, _| ()).unwrap();
        let (ist, soll) = (e.netz.volumen() / teil.volumen(), 1.0 - (1.0 - 1.2f64 / 8.0).powi(2));
        assert!((ist - soll).abs() < 0.02, "{ist} {soll}");
    }

    /// Haut messen: der größte Hohlraum endet genau 1,5 mm unter der Oberfläche.
    #[test]
    fn hautdicke_stimmt() {
        let teil = quader([0.0; 3], [30.0, 20.0, 16.0]);
        let e = auftrag(Art::Gyroid, Haut::Geschlossen(1.5)).bauen(&teil, 0.5, |_, _| ()).unwrap();
        let innen = Netz { p: e.netz.p[8..].to_vec(), d: Vec::new() };
        let (lo, hi) = innen.kasten();
        for k in 0..3 {
            assert!((lo[k] - 1.5).abs() < 0.02 && (teil.kasten().1[k] - hi[k] - 1.5).abs() < 0.02, "{lo:?} {hi:?}");
        }
    }

    /// Bauteilkanten bleiben scharf: jeder Netzpunkt liegt am Bauteil oder innen, und die
    /// Kante oben am Quader ist mit Punkten besetzt statt abgefast.
    #[test]
    fn kanten_bleiben_scharf() {
        let teil = quader([0.0; 3], [30.0, 20.0, 16.0]);
        let e = auftrag(Art::Gyroid, Haut::Offen(1.5, oben(&teil))).bauen(&teil, 0.8, |_, _| ()).unwrap();
        assert!(e.netz.geschlossen());
        let auf_kante = e.netz.p.iter().filter(|p| p[2] > 15.97 && p[1] < 0.03).count();
        assert!(auf_kante >= 30, "{auf_kante}");
        // Nur Haut und Gitter unterscheiden sich vom vollen Quader, die Ecken sind da
        for x in [0.0, 30.0] {
            assert!(e.netz.p.iter().any(|p| (p[0] - x).abs() + p[1] + (16.0 - p[2]) < 0.1));
        }
    }

    #[test]
    fn verstaerkung_macht_schwerer() {
        let teil = quader([0.0; 3], [30.0, 20.0, 16.0]);
        let v = |verlauf| {
            let mut a = auftrag(Art::Gyroid, Haut::Keine);
            a.verlauf = verlauf;
            a.bauen(&teil, 0.5, |_, _| ()).unwrap().netz.volumen()
        };
        let ohne = v(Verlauf::Kein);
        for x in [Verlauf::Rand, Verlauf::Achse(2, true), Verlauf::Flaechen(oben(&teil))] {
            assert!(v(x) > 1.1 * ohne);
        }
    }

    #[test]
    fn schnitt_passt_zum_koerper() {
        let teil = quader([0.0; 3], [30.0, 20.0, 16.0]);
        let r = auftrag(Art::Waben, Haut::Geschlossen(1.5)).schnitt(&teil, 2, 8.0);
        let f: f32 = r.iter().map(|x| flaeche(x)).sum();
        println!("{} Ringe, {} Punkte, {f} mm2", r.len(), r.iter().map(Vec::len).sum::<usize>());
        assert!(r.len() > 5 && f > 150.0 && f < 420.0, "{f}");
    }
}
