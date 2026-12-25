//! Stabwerk zwischen Lagern: aus vielen möglichen Stäben bleiben die besten übrig. Weil jeder Stab
//! nur begrenzt dick werden darf, verteilt sich die Kraft auf mehrere, die sich verzweigen.

use crate::gitter::V;
use crate::kern::{dot, sub};

#[derive(Clone)]
pub struct Fachwerk {
    pub knoten: Vec<V>,
    pub fest: Vec<bool>,
    /// Mögliche Stäbe
    pub staebe: Vec<(usize, usize)>,
    /// Verbindungen innerhalb eines Lagers: starr und umsonst
    pub starr: Vec<(usize, usize)>,
    /// Je Lastfall: Knoten und Kraft
    pub lasten: Vec<Vec<(usize, V)>>,
    /// Spiegelbilder eines Stabs bekommen dieselbe Nummer
    pub gruppe: Vec<usize>,
    /// Üblicher Querschnitt (mm²), für die Biegung
    pub stab: f32,
}

impl Fachwerk {
    /// Querschnitt je Stab. `raum`: Volumen aller Stäbe, `dick`: größter Querschnitt,
    /// `ansatz`: so viel Länge kostet jeder Stab zusätzlich, damit nicht lauter kurze entstehen
    pub fn loesen(&self, raum: f32, dick: f32, ansatz: f32, runden: usize, melden: &dyn Fn(f32)) -> Vec<f32> {
        self.rechnen(raum, dick, ansatz, runden, 1.2, melden).0
    }

    /// Nur die Dicken der Stäbe bestimmen, ohne welche auszusortieren. Dazu die Nachgiebigkeit
    /// (je Kraft gleich gewichtet): riesig, wenn das Stabwerk wackelt
    pub fn dicken(&self, raum: f32, dick: f32) -> (Vec<f32>, f64) {
        self.rechnen(raum, dick, 0.0, 25, 0.0, &|_| ())
    }

    fn rechnen(&self, raum: f32, dick: f32, ansatz: f32, runden: usize, streng: f32, melden: &dyn Fn(f32)) -> (Vec<f32>, f64) {
        // Nummern der beweglichen Richtungen
        let mut frei = vec![usize::MAX; self.knoten.len()];
        let mut n = 0;
        for (i, f) in frei.iter_mut().enumerate().filter(|(i, _)| !self.fest[*i]) {
            let _ = i;
            *f = n;
            n += 3;
        }
        let m = self.staebe.len();
        if n == 0 || m == 0 {
            return (vec![0.0; m], f64::MAX);
        }
        let geo = |s: &(usize, usize)| -> (V, f32) {
            let d = sub(self.knoten[s.1], self.knoten[s.0]);
            let l = dot(d, d).sqrt().max(1e-3);
            (d.map(|x| x / l), l)
        };
        let form: Vec<(V, f32)> = self.staebe.iter().map(geo).collect();
        let kosten: Vec<f32> = form.iter().map(|f| f.1 + ansatz).collect();
        // Die Knoten sind verwachsen, keine Gelenke: quer zur Achse hält jeder Stab durch Biegung
        // ein wenig mit. Ohne das wackelt fast jedes schlanke Stabwerk
        let quer = |l: f32| (0.95 * self.stab / (l * l)).min(0.3);
        let duenn = 1e-5 * dick;
        let mut a = vec![(raum / kosten.iter().sum::<f32>()).min(dick); m];
        let mut gewicht: Vec<f64> = Vec::new();
        let mut weich = 0.0;
        for runde in 0..runden {
            let t = runde as f32 / runden as f32;
            melden(t);
            // Halbe Sachen lohnen sich gegen Ende immer weniger: ganz oder gar nicht
            let p = 1.0 + streng * ((t - 0.4) / 0.4).clamp(0.0, 1.0);
            let mut k = vec![0.0f64; n * n];
            let mut dazu = |s: &(usize, usize), (r, l): (V, f32), a: f32| {
                let w = f64::from(a / l);
                let b = quer(l);
                for (i, vi) in [(s.0, 1.0), (s.1, -1.0)] {
                    for (j, vj) in [(s.0, 1.0), (s.1, -1.0)] {
                        if frei[i] == usize::MAX || frei[j] == usize::MAX {
                            continue;
                        }
                        for x in 0..3 {
                            for y in 0..3 {
                                k[(frei[i] + x) * n + frei[j] + y] += w * vi * vj * f64::from((1.0 - b) * r[x] * r[y] + if x == y { b } else { 0.0 });
                            }
                        }
                    }
                }
            };
            for ((s, f), a) in self.staebe.iter().zip(&form).zip(&a) {
                dazu(s, *f, dick * (a / dick).powf(p));
            }
            for s in &self.starr {
                dazu(s, geo(s), 300.0 * dick);
            }
            for i in 0..n {
                k[i * n + i] += 1e-9 * f64::from(dick);
            }
            zerlegen(&mut k, n);
            let mut nutzen = vec![0.0f64; m];
            weich = 0.0;
            for (fall, last) in self.lasten.iter().enumerate() {
                let mut u = vec![0.0f64; n];
                for (i, f) in last.iter().filter(|(i, _)| frei[*i] != usize::MAX) {
                    (0..3).for_each(|x| u[frei[*i] + x] += f64::from(f[x]));
                }
                let kraft = u.clone();
                einsetzen(&k, n, &mut u);
                let c: f64 = kraft.iter().zip(&u).map(|(f, u)| f * u).sum();
                weich += c / last.iter().map(|(_, f)| f64::from(dot(*f, *f)).sqrt()).sum::<f64>().powi(2).max(1e-30);
                if runde == 0 {
                    gewicht.push(1.0 / c.max(1e-30));
                }
                // Alle Lastfälle sollen am Ende ähnlich gut dastehen
                let g = gewicht[fall];
                for (i, (s, (r, l))) in self.staebe.iter().zip(&form).enumerate() {
                    let an = |q: usize, x: usize| if frei[q] == usize::MAX { 0.0 } else { u[frei[q] + x] };
                    let d: [f64; 3] = std::array::from_fn(|x| an(s.1, x) - an(s.0, x));
                    let laengs: f64 = (0..3).map(|x| d[x] * f64::from(r[x])).sum();
                    let b = f64::from(quer(*l));
                    let arbeit = (1.0 - b) * laengs * laengs + b * d.iter().map(|d| d * d).sum::<f64>();
                    nutzen[i] += g * arbeit / f64::from(*l) * f64::from(p * (a[i] / dick).powf(p - 1.0));
                }
            }
            // Spiegelbilder gleich behandeln
            let mut summe = vec![(0.0f64, 0.0f64); m];
            nutzen.iter().zip(&self.gruppe).for_each(|(x, g)| { summe[*g].0 += x; summe[*g].1 += 1.0 });
            let quote: Vec<f64> = self.gruppe.iter().zip(&kosten).map(|(g, l)| (summe[*g].0 / summe[*g].1 / f64::from(*l)).sqrt()).collect();
            let hoch = quote.iter().copied().fold(1e-30, f64::max);
            let (mut lo, mut hi) = (hoch * 1e-9, hoch * 1e3);
            let alt = a.clone();
            for _ in 0..50 {
                let l = (lo * hi).sqrt();
                let mut v = 0.0;
                for i in 0..m {
                    a[i] = (alt[i] * (quote[i] / l).clamp(0.3, 3.0) as f32).clamp(duenn, dick);
                    v += a[i] * form[i].1;
                }
                if v > raum { lo = l } else { hi = l }
            }
        }
        (a, weich)
    }
}

/// Cholesky-Zerlegung, unteres Dreieck
fn zerlegen(k: &mut [f64], n: usize) {
    for i in 0..n {
        let (oben, zeile) = k.split_at_mut(i * n);
        for j in 0..i {
            let andere = &oben[j * n..j * n + j + 1];
            let s: f64 = zeile[..j].iter().zip(andere).map(|(a, b)| a * b).sum();
            zeile[j] = (zeile[j] - s) / andere[j];
        }
        let s: f64 = zeile[..i].iter().map(|x| x * x).sum();
        zeile[i] = (zeile[i] - s).max(1e-12).sqrt();
    }
}

fn einsetzen(k: &[f64], n: usize, u: &mut [f64]) {
    for i in 0..n {
        let s: f64 = k[i * n..i * n + i].iter().zip(u.iter()).map(|(a, b)| a * b).sum();
        u[i] = (u[i] - s) / k[i * n + i];
    }
    for i in (0..n).rev() {
        u[i] /= k[i * n + i];
        let x = u[i];
        u[..i].iter_mut().zip(&k[i * n..i * n + i]).for_each(|(u, a)| *u -= a * x);
    }
}
