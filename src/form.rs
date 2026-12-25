//! Generatives Design: Topologieoptimierung im Bauteil.
//!
//! Das Bauteil wird in Würfel zerlegt. Jeder bekommt eine Dichte; Runde für Runde wandert
//! Material dorthin, wo es die Kräfte am steifsten trägt (SIMP mit Dichtefilter und
//! Projektion). Aus der Dichte entsteht zuletzt eine glatte Oberfläche; Bohrungen und
//! Außenflächen kommen dabei wieder genau vom Original.

use crate::bau::{Felder, Fein, kruemel};
use crate::fem::{Loeser, U, ecken};
use crate::gitter::V;
use crate::kern::{Genau, Netz, Raster};

pub struct Last {
    /// Dreiecke, an denen die Kraft angreift
    pub flaechen: Vec<usize>,
    /// Newton
    pub kraft: V,
}

pub struct Formauftrag {
    pub fest: Vec<usize>,
    /// Jede Last ist ein eigener Lastfall
    pub lasten: Vec<Last>,
    /// Weitere Flächen, an denen Material stehen bleibt
    pub halten: Vec<usize>,
    /// So viel Material bleibt um alle gewählten Flächen stehen (mm)
    pub rand: f32,
    /// Zielanteil am Volumen, 0..1
    pub anteil: f32,
    /// Ungefähre Mindestdicke der Streben (mm)
    pub dicke: f32,
    /// Spiegelgleich in X, Y, Z
    pub gleich: [bool; 3],
    pub elemente: usize,
    pub runden: usize,
    /// Elastizitätsmodul (MPa)
    pub e_modul: f32,
    /// Reststeifigkeit leerer Würfel, anfangs und am Ende
    pub leer: (f32, f32),
    /// Anfangs so viel mehr Material (Anteil), das bis zur Hälfte der Runden wieder verschwindet:
    /// erst entstehen durchgehende Wege, dann fällt weg, was wenig trägt
    pub zuviel: f32,
    /// Reichweite des Filters in Strebendicken: mehr verhindert dünne Wände
    pub filter: f32,
    /// Exponent der Steifigkeit in der ersten Runde und höchstens
    pub exponent: (f32, f32),
    /// Höchstens so viele Löserschritte je Runde
    pub schritte: usize,
    /// Wie steil Zwischentöne am Ende weggedrückt werden (1 = gar nicht)
    pub scharf: f32,
    /// Erlaubter Restfehler des Lösers, anfangs und gegen Ende
    pub rest: (f64, f64),
}

pub struct Form {
    pub netz: Netz,
    pub lose: usize,
    /// Rechenwürfel (mm)
    pub schritt: f32,
    /// Je Lastfall: so weit gibt die Kraftstelle nach (mm) und Vergleichsspannung (MPa), Richtwerte
    pub werte: Vec<(f32, f32)>,
    /// Dasselbe beim vollen Teil (mm)
    pub voll: f32,
    pub cg: usize,
    /// „Verzweigte Streben“ hat geklappt (nur Lager verbinden)
    pub verzweigt: bool,
}

pub const LEER: f32 = 1e-4;

/// Was eine Optimierung liefert: Dichte je Würfel und das weiche Feld im vollen Kasten.
pub struct Lauf {
    pub dichte: Vec<f32>,
    pub feld: Vec<f32>,
    pub voll: f32,
    pub cg: usize,
}

pub struct Gitternetz {
    pub r: Raster,
    /// Nummern der Würfel im Bauteil (im vollen Kasten)
    pub aktiv: Vec<u32>,
    /// Erster Knoten dazu
    pub knoten: Vec<u32>,
    /// Muss Material bleiben, je Würfel im Bauteil
    pub stehen: Vec<bool>,
    /// Gehört zum Nachbarteil, an dem das Bauteil anliegt: dort zählt keine Spannung. Leer = nirgends
    pub nachbar: Vec<bool>,
}

impl Gitternetz {
    /// Das Nachbarteil ist in Wirklichkeit viel dicker als die eine Schicht Würfel, die hier
    /// mitrechnet: es soll die Kraft verteilen, ohne sich zwischen den Streben durchzubiegen
    fn steif(&self, mut x: Vec<f32>) -> Vec<f32> {
        #[cfg(test)]
        let mal = std::env::var("GW_P").ok().and_then(|x| x.parse().ok()).unwrap_or(STEIF);
        #[cfg(not(test))]
        let mal = STEIF;
        x.iter_mut().zip(&self.nachbar).filter(|x| *x.1).for_each(|x| *x.0 *= mal);
        x
    }
}

const STEIF: f32 = 20.0;

/// Geglättet mit einem Zelt der halben Breite `r` (in Würfeln), Achse für Achse.
pub fn zelt(f: &mut Vec<f32>, n: [usize; 3], r: f32) {
    let w: Vec<f32> = (0..).map(|i| 1.0 - i as f32 / r).take_while(|w| *w > 0.0).collect();
    let schritt = [1, n[0], n[0] * n[1]];
    let mut aus = vec![0.0f32; f.len()];
    for a in 0..3 {
        let s = schritt[a];
        aus.iter_mut().zip(f.iter()).for_each(|(x, y)| *x = y * w[0]);
        for (q, w) in w.iter().enumerate().skip(1) {
            let block = s * n[a];
            if q >= n[a] {
                break;
            }
            for (x, y) in aus.chunks_mut(block).zip(f.chunks(block)) {
                let v = q * s;
                x[..block - v].iter_mut().zip(&y[v..]).for_each(|(x, y)| *x += w * y);
                x[v..].iter_mut().zip(&y[..block - v]).for_each(|(x, y)| *x += w * y);
            }
        }
        std::mem::swap(f, &mut aus);
    }
}

/// Weiches Feld aus Werten an Würfelmitten (quadratische B-Splines).
pub fn weich(r: &Raster, f: &[f32], p: V) -> f32 {
    let mut ix = [[0usize; 3]; 3];
    let mut w = [[0.0f32; 3]; 3];
    for a in 0..3 {
        let u = ((p[a] - r.o[a]) / r.h).clamp(0.0, (r.n[a] - 1) as f32);
        let i = u.round();
        let t = u - i;
        w[a] = [0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t)];
        ix[a] = [-1.0, 0.0, 1.0].map(|d: f32| (i + d).clamp(0.0, (r.n[a] - 1) as f32) as usize);
    }
    let mut s = 0.0;
    for k in 0..3 {
        for j in 0..3 {
            let z = r.n[0] * (ix[1][j] + r.n[1] * ix[2][k]);
            let q = w[0][0] * f[z + ix[0][0]] + w[0][1] * f[z + ix[0][1]] + w[0][2] * f[z + ix[0][2]];
            s += q * w[1][j] * w[2][k];
        }
    }
    s
}

impl Formauftrag {
    /// Alle Dreiecke, um die Material stehen bleibt, samt Lochböden
    fn gehalten(&self, teil: &Netz) -> Vec<usize> {
        let mut g: Vec<usize> = self.fest.iter().chain(&self.halten).chain(self.lasten.iter().flat_map(|l| &l.flaechen)).copied().collect();
        g.sort_unstable();
        g.dedup();
        g.extend(teil.boeden(&g));
        g.sort_unstable();
        g
    }

    fn zerlegen(&self, teil: &Netz) -> Result<(Gitternetz, Vec<bool>, Vec<U>), String> {
        let (lo, hi) = teil.kasten();
        let mut h = (teil.volumen() as f32 / self.elemente as f32).cbrt();
        // Der Kasten selbst darf nicht zu groß werden (sperrige, dünne Teile)
        while (0..3).map(|k| (hi[k] - lo[k]) / h + 1.0).product::<f32>() > 1_200_000.0 {
            h *= 1.05;
        }
        let n = [0, 1, 2].map(|k| ((hi[k] - lo[k]) / h).round().max(1.0) as usize);
        // Mittig, damit Spiegeln Würfel auf Würfel abbildet; ein Hauch daneben für die Strahlen
        let o = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]) - 0.5 * (n[k] - 1) as f32 * h + h * [0.0031, 0.0017, 0.0023][k]);
        let r = Raster { o, h, n };
        let tri = |f: &[usize]| -> Vec<[V; 3]> { f.iter().map(|i| teil.ecken(*i)).collect() };
        let alle: Vec<usize> = (0..teil.d.len()).collect();
        let mut tiefe = r.abstand(&tri(&alle)).0;
        r.vorzeichen(teil, &mut tiefe);
        let aktiv: Vec<u32> = (0..tiefe.len()).filter(|i| tiefe[*i] < 0.0).map(|i| i as u32).collect();
        if aktiv.len() < 200 {
            return Err(tx!("Das Bauteil ist zu dünn für diese Rechnung.", "The part is too thin for this calculation."));
        }
        let (ny, nz) = (n[0] + 1, (n[0] + 1) * (n[1] + 1));
        let erster = |i: usize| i % n[0] + ny * (i / n[0] % n[1]) + nz * (i / (n[0] * n[1]));
        let knoten: Vec<u32> = aktiv.iter().map(|i| erster(*i as usize) as u32).collect();
        let anzahl = nz * (n[2] + 1);
        let v = ecken(n);
        let an_flaeche = |f: &[usize], weit: f32| -> Vec<bool> {
            let d = r.abstand(&tri(f)).0;
            aktiv.iter().map(|i| d[*i as usize] < weit).collect()
        };
        let stehen = an_flaeche(&self.gehalten(teil), self.rand.max(1.2 * h));
        let mut fest = vec![false; anzahl];
        // Festgehalten werden nur die Knoten an der Fläche, sonst wird das Teil rechnerisch kürzer
        let rk = Raster { o: o.map(|x| x - 0.5 * h), h, n: n.map(|x| x + 1) };
        let nah = rk.abstand(&tri(&self.fest)).0;
        for (k, _) in knoten.iter().zip(an_flaeche(&self.fest, 0.9 * h)).filter(|x| x.1) {
            v.iter().map(|e| *k as usize + e).filter(|k| nah[*k] < 0.6 * h).for_each(|k| fest[k] = true);
        }
        if !fest.iter().any(|x| *x) {
            return Err(tx!("An den Befestigungen liegt zu wenig Material.", "There is too little material at the fixed faces."));
        }
        let mut lasten = Vec::new();
        for l in &self.lasten {
            let mut f: U = vec![[0.0; 3]; anzahl];
            let mut zahl = 0.0;
            for (k, _) in knoten.iter().zip(an_flaeche(&l.flaechen, 0.9 * h)).filter(|x| x.1) {
                for e in v {
                    let k = *k as usize + e;
                    if !fest[k] {
                        zahl += 1.0;
                        (0..3).for_each(|a| f[k][a] += l.kraft[a]);
                    }
                }
            }
            if zahl == 0.0 {
                return Err(tx!("Eine Kraft greift genau dort an, wo das Teil befestigt ist. Bitte andere Flächen wählen.", "A force acts exactly where the part is fixed. Please pick other faces."));
            }
            f.iter_mut().for_each(|x| *x = x.map(|x| x / zahl));
            lasten.push(f);
        }
        Ok((Gitternetz { r, aktiv, knoten, stehen, nachbar: Vec::new() }, fest, lasten))
    }

    pub fn bauen(&self, teil: &Netz, melden: impl Fn(f32, &str)) -> Result<Form, String> {
        melden(0.02, &tx!("Bauteil in Würfel zerlegen", "Splitting the part into cubes"));
        let (g, fest, lasten) = self.zerlegen(teil)?;
        let (r, n, m) = (g.r, g.r.n, g.aktiv.len());
        let bleibt = g.stehen.iter().filter(|x| **x).count() as f32 / m as f32;
        if bleibt > 0.8 * self.anteil {
            return Err(tx!("Allein das Material um die gewählten Flächen macht schon {:.0} % aus. Mehr Material erlauben, den Rand dünner machen oder kleinere Flächen wählen.", "The material around the picked faces alone already takes {:.0} %. Allow more material, make the rim thinner or pick smaller faces.",
                100.0 * bleibt
            ));
        }
        let mut loeser = Loeser::neu(n, &g.knoten, fest);
        let mut u: Vec<U> = lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        let start = ((self.anteil - bleibt) / (1.0 - bleibt)).clamp(0.02, 1.0);
        let start = g.stehen.iter().map(|s| if *s { 1.0 } else { start }).collect();
        let lauf = self.optimieren(&g, &mut loeser, &lasten, &mut u, start, self.anteil * m as f32, &|t, was| melden(0.05 + 0.8 * t, was))?;
        let (feld, voll, mut cg) = (lauf.feld, lauf.voll, lauf.cg);
        melden(0.86, &tx!("Glatte Form erzeugen", "Building the smooth shape"));
        let (netz, lose, grenze) = self.haut(teil, &g, &feld)?;
        melden(0.92, &tx!("Fertige Form nachrechnen", "Checking the finished shape"));
        // Nachrechnen mit der fertigen Form: jeder Würfel ist da oder nicht
        let da: Vec<bool> = g.aktiv.iter().zip(&g.stehen).map(|(i, s)| {
            let i = *i as usize;
            *s || weich(&r, &feld, r.ort(i % n[0], i / n[0] % n[1], i / (n[0] * n[1]))) > grenze
        }).collect();
        let werte = self.nachrechnen(&g, &mut loeser, &lasten, &mut u, &da, &mut cg);
        Ok(Form { netz, lose, schritt: r.h, werte, voll, cg, verzweigt: false })
    }

    /// Je Lastfall Nachgeben und Spannung, wenn nur die Würfel `da` aus Material sind.
    pub fn nachrechnen(&self, g: &Gitternetz, loeser: &mut Loeser, lasten: &[U], u: &mut [U], da: &[bool], cg: &mut usize) -> Vec<(f32, f32)> {
        loeser.setzen(&g.steif(da.iter().map(|d| if *d { 1.0 } else { self.leer.1 }).collect()));
        lasten.iter().zip(u).map(|(f, u)| {
            *cg += loeser.loesen(f, u, 2e-3, self.schritte.max(200)).0;
            (nachgeben(f, u) / (self.e_modul * g.r.h), spannung(g, u, da))
        }).collect()
    }

    /// Verteilt `ziel` Würfel Material ab der Startverteilung `x`.
    #[allow(clippy::too_many_arguments)]
    pub fn optimieren(&self, g: &Gitternetz, loeser: &mut Loeser, lasten: &[U], u: &mut [U], mut x: Vec<f32>, ziel: f32, melden: &dyn Fn(f32, &str)) -> Result<Lauf, String> {
        let (r, n, m) = (g.r, g.r.n, g.aktiv.len());
        let mut cg = 0;

        // Volles Teil: Maßstab für die Lastfälle
        loeser.setzen(&g.steif(vec![1.0; m]));
        let mut gewicht = Vec::new();
        let mut voll = 0.0f32;
        for (f, u) in lasten.iter().zip(u.iter_mut()) {
            cg += loeser.loesen(f, u, 1e-3, 200).0;
            let c: f32 = f.iter().zip(u.iter()).map(|(f, u)| f[0] * u[0] + f[1] * u[1] + f[2] * u[2]).sum();
            if !(c > 0.0) {
                return Err(tx!("Die Kräfte bewirken hier nichts. Bitte Richtung und Flächen prüfen.", "The forces have no effect here. Please check their direction and faces."));
            }
            // Zwischen „nach Energie“ und „alle gleich wichtig“
            gewicht.push(1.0 / c.sqrt());
            voll = voll.max(nachgeben(f, u) / (self.e_modul * r.h));
        }

        let radius = (self.filter * self.dicke / r.h).max(1.6);
        let voll_raster = |x: &[f32]| {
            let mut f = vec![0.0f32; r.anzahl()];
            g.aktiv.iter().zip(x).for_each(|(i, x)| f[*i as usize] = *x);
            f
        };
        let filtern = |x: &[f32]| -> Vec<f32> {
            let mut f = voll_raster(x);
            zelt(&mut f, n, radius);
            g.aktiv.iter().map(|i| f[*i as usize]).collect()
        };
        let summe = filtern(&vec![1.0; m]);
        let mut dichte = x.clone();
        let steht = g.stehen.iter().filter(|s| **s).count() as f32;
        for runde in 0..self.runden {
            let t = runde as f32 / self.runden as f32;
            melden(t, &tx!("Runde {} von {}: Material verteilen", "Round {} of {}: distributing material", runde + 1, self.runden));
            let p = (self.exponent.0 + 3.5 * t).min(self.exponent.1);
            let leer = if t < 0.7 { self.leer.0 * (self.leer.1 / self.leer.0).powf(t / 0.7) } else { self.leer.1 };
            let beta = if t < 0.5 { 1.0 } else { 1.0 + (self.scharf - 1.0) * 2.0 * (t - 0.5) };
            loeser.setzen(&g.steif(dichte.iter().map(|d| leer + (1.0 - leer) * d.powf(p)).collect()));
            let mut dc = vec![0.0f32; m];
            for ((f, u), w) in lasten.iter().zip(u.iter_mut()).zip(&gewicht) {
                cg += loeser.loesen(f, u, if t < 0.6 { self.rest.0 } else { self.rest.1 }, self.schritte).0;
                dc.iter_mut().zip(loeser.energie(u)).zip(&dichte).for_each(|((c, e), d)| *c += w * p * d.powf(p - 1.0) * e);
            }
            let (th, nenner) = ((0.5 * beta).tanh(), 2.0 * (0.5 * beta).tanh());
            let projektion = |f: f32| (th + (beta * (f - 0.5)).tanh()) / nenner;
            let steigung = |f: f32| beta * (1.0 - (beta * (f - 0.5)).tanh().powi(2)) / nenner;
            let glatt: Vec<f32> = filtern(&x).iter().zip(&summe).map(|(f, s)| f / s).collect();
            let kette = |d: &dyn Fn(usize) -> f32| -> Vec<f32> {
                filtern(&(0..m).map(|i| if g.stehen[i] { 0.0 } else { d(i) * steigung(glatt[i]) / summe[i] }).collect::<Vec<_>>())
            };
            let (mut dc, mut dv) = (kette(&|i| dc[i]), kette(&|_| 1.0));
            self.spiegeln(g, &mut dc);
            self.spiegeln(g, &mut dv);
            let quote: Vec<f32> = dc.iter().zip(&dv).map(|(c, v)| (c / v.max(1e-9)).max(0.0)).collect();
            let hoch = quote.iter().copied().fold(0.0, f32::max).max(1e-30);
            let ziel = if self.zuviel > 0.0 { ziel + (ziel - steht).max(0.0) * self.zuviel * (1.0 - t / 0.55).max(0.0) } else { ziel };
            let ziel = ziel.min(0.95 * m as f32);
            let (mut a, mut b) = (hoch * 1e-9, hoch * 10.0);
            let schritt = if t < 0.8 { 0.2 } else { 0.1 };
            let mut neu = x.clone();
            for _ in 0..26 {
                let l = (a * b).sqrt();
                for i in 0..m {
                    if !g.stehen[i] {
                        neu[i] = (x[i].max(1e-3) * (quote[i] / l).sqrt()).clamp(x[i] - schritt, x[i] + schritt).clamp(0.0, 1.0);
                    }
                }
                let f = filtern(&neu);
                let mut v = 0.0;
                for i in 0..m {
                    dichte[i] = if g.stehen[i] { 1.0 } else { projektion(f[i] / summe[i]).clamp(0.0, 1.0) };
                    v += dichte[i];
                }
                if v > ziel { a = l } else { b = l }
            }
            x = neu;
        }

        // Ohne die Würfel um die gewählten Flächen: deren Stufen sollen nicht durchscheinen, der
        // Rand kommt gleich genau dazu. Die Streben werden dafür in ihn hinein verlängert.
        let frei: Vec<f32> = g.stehen.iter().map(|s| if *s { 0.0 } else { 1.0 }).collect();
        let nur: Vec<f32> = x.iter().zip(&frei).map(|(x, f)| x * f).collect();
        let feld: Vec<f32> = filtern(&nur).iter().zip(filtern(&frei)).map(|(a, b)| {
            // Bewusst ohne die steile Projektion der Rechnung: sie macht Treppen, die als Riefen
            // auf den Flächen zu sehen wären
            if b > 1e-4 { a / b } else { 0.0 }
        }).collect();
        let mut feld = self.auffuellen(g, voll_raster(&feld));
        // Einmal über die Nachbarn mitteln (Summe der Zeltgewichte: 2 je Achse)
        zelt(&mut feld, n, 2.0);
        feld.iter_mut().for_each(|x| *x /= 8.0);
        Ok(Lauf { dichte, feld, voll, cg })
    }

    /// Mittelt Werte über die gewünschten Spiegelebenen.
    fn spiegeln(&self, g: &Gitternetz, f: &mut [f32]) {
        let n = g.r.n;
        for a in (0..3).filter(|a| self.gleich[*a]) {
            let mut voll = vec![f32::NAN; g.r.anzahl()];
            g.aktiv.iter().zip(f.iter()).for_each(|(i, x)| voll[*i as usize] = *x);
            for (i, x) in g.aktiv.iter().zip(f.iter_mut()) {
                let i = *i as usize;
                let mut c = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
                c[a] = n[a] - 1 - c[a];
                let y = voll[c[0] + n[0] * (c[1] + n[1] * c[2])];
                if !y.is_nan() {
                    *x = 0.5 * (*x + y);
                }
            }
        }
    }

    /// Setzt die Dichte über den Rand des Bauteils hinaus fort, damit die Form an der
    /// Außenfläche gerade abgeschnitten und nicht rund wird.
    fn auffuellen(&self, g: &Gitternetz, mut f: Vec<f32>) -> Vec<f32> {
        let n = g.r.n;
        let mut bekannt = vec![false; f.len()];
        g.aktiv.iter().for_each(|i| bekannt[*i as usize] = true);
        for _ in 0..3 {
            let (alt, war) = (f.clone(), bekannt.clone());
            for i in (0..f.len()).filter(|i| !war[*i]) {
                let c = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
                let (mut s, mut z) = (0.0, 0.0);
                for q in 0..27 {
                    let d = [q % 3, q / 3 % 3, q / 9];
                    if (0..3).all(|k| c[k] + d[k] >= 1 && c[k] + d[k] <= n[k]) {
                        let j = c[0] + d[0] - 1 + n[0] * (c[1] + d[1] - 1 + n[1] * (c[2] + d[2] - 1));
                        if war[j] {
                            s += alt[j];
                            z += 1.0;
                        }
                    }
                }
                if z > 0.0 {
                    f[i] = s / z;
                    bekannt[i] = true;
                }
            }
        }
        f
    }

    fn haut(&self, teil: &Netz, g: &Gitternetz, feld: &[f32]) -> Result<(Netz, usize, f32), String> {
        let mut h = 0.5 * g.r.h;
        while Raster::um(teil.kasten(), h).anzahl() > 5_000_000 {
            h *= 1.05;
        }
        let rf = Raster::um(teil.kasten(), h);
        let tri = |f: &[usize]| -> Vec<[V; 3]> { f.iter().map(|i| teil.ecken(*i)).collect() };
        let (mut tiefe, wer) = rf.abstand(&tri(&(0..teil.d.len()).collect::<Vec<_>>()));
        rf.vorzeichen(teil, &mut tiefe);
        let f = Felder { r: rf, tiefe, wer, haut: rf.abstand(&tri(&self.gehalten(teil))).0, dick: Vec::new() };
        // Dichte, ab der es Material ist: so gewählt, dass der Zielanteil herauskommt
        let (nx, lage) = (rf.n[0], rf.n[0] * rf.n[1]);
        let (mut werte, mut innen) = (Vec::new(), 0usize);
        for i in (0..f.tiefe.len()).filter(|i| f.tiefe[*i] < 0.0) {
            innen += 1;
            if f.haut[i] > self.rand {
                werte.push(weich(&g.r, feld, rf.ort(i % nx, i / nx % rf.n[1], i / lage)));
            }
        }
        if werte.is_empty() {
            return Err(tx!("Um die gewählten Flächen bleibt alles stehen. Den Rand dünner machen.", "Everything around the picked faces is kept. Make the rim thinner."));
        }
        let platz = ((self.anteil * innen as f32) as usize).saturating_sub(innen - werte.len()).min(werte.len() - 1);
        let grenze = werte.select_nth_unstable_by(platz, |a, b| b.total_cmp(a)).1.clamp(0.1, 0.7);
        drop(werte);
        // Dichte grob in Millimeter umgerechnet, damit sie sich mit Abständen vergleichen lässt
        let stoff = |p: V, _: f32, halten: f32, _: f32| {
            // Weich verbunden: gibt Kehlen, wo Streben in den Rand laufen
            let (a, b, k) = ((grenze - weich(&g.r, feld, p)) * 3.0 * g.r.h, halten - self.rand, g.r.h);
            let q = (k - (a - b).abs()).max(0.0);
            a.min(b) - q * q / (4.0 * k)
        };
        let fein = Fein { stoff: &stoff, teil, f: &f };
        let mut netz = rf.oberflaeche(|k, s| {
            for (z, w) in s.iter_mut().enumerate() {
                let i = z + k * lage;
                let t = f.tiefe[i];
                *w = if t > 1.8 * h { t } else { t.max(stoff(rf.ort(z % nx, z / nx, k), t, f.haut[i], 0.0)) };
            }
        }, crate::bau::DREIECKE, Some(&fein as &dyn Genau)).ok_or(tx!("Die Form ist zu fein geworden. Bitte gröber rechnen.", "The shape became too fine. Please use a coarser accuracy."))?;
        let lose = kruemel(&mut netz, 0.15);
        glaetten(&mut netz, |p| f.r.lesen(&f.tiefe, p) < -0.15 * h);
        if netz.d.is_empty() {
            return Err(tx!("Es bleibt kein Material übrig. Bitte mehr Material erlauben.", "No material is left. Please allow more material."));
        }
        Ok((netz, lose, grenze))
    }
}

/// Nimmt Riefen aus der Oberfläche, ohne sie schrumpfen zu lassen (Taubin). Nur Punkte, für
/// die `frei` gilt, wandern: Bohrungen und Außenflächen bleiben genau.
pub fn glaetten(netz: &mut Netz, frei: impl Fn(V) -> bool) {
    let frei: Vec<bool> = netz.p.iter().map(|p| frei(*p)).collect();
    for lauf in 0..16 {
        let mut s = vec![([0.0f32; 3], 0.0f32); netz.p.len()];
        for t in &netz.d {
            for k in 0..3 {
                let (a, b) = (t[k] as usize, netz.p[t[(k + 1) % 3] as usize]);
                (0..3).for_each(|i| s[a].0[i] += b[i]);
                s[a].1 += 1.0;
            }
        }
        let w = if lauf % 2 == 0 { 0.5 } else { -0.53 };
        for ((p, (m, n)), _) in netz.p.iter_mut().zip(&s).zip(&frei).filter(|x| *x.1 && x.0.1.1 > 0.0) {
            (0..3).for_each(|i| p[i] += w * (m[i] / n - p[i]));
        }
    }
}

/// Weg der Kraftstelle in Richtung der Kraft, gemittelt über die Angriffsfläche. Der größte
/// Wert irgendwo am Teil taugt nicht: dünne Ränder sind im Würfelmodell örtlich zu weich.
pub fn nachgeben(f: &U, u: &U) -> f32 {
    let (mut arbeit, mut k) = (0.0f64, [0.0f64; 3]);
    for (f, u) in f.iter().zip(u) {
        for i in 0..3 {
            arbeit += f64::from(f[i] * u[i]);
            k[i] += f64::from(f[i]);
        }
    }
    (arbeit / k.iter().map(|x| x * x).sum::<f64>().sqrt()) as f32
}

/// Vergleichsspannung (von Mises, MPa) in den Würfelmitten; nimmt den Wert, unter dem
/// 99,5 % des Materials liegen, denn einzelne Würfelecken rechnen immer zu hoch.
pub fn spannung(g: &Gitternetz, u: &U, da: &[bool]) -> f32 {
    let v = ecken(g.r.n);
    let nu = 0.33f32;
    let (l, m) = (nu / ((1.0 + nu) * (1.0 - 2.0 * nu)), 0.5 / (1.0 + nu));
    let mut s: Vec<f32> = g.knoten.iter().zip(da).enumerate().filter(|(i, x)| *x.1 && !g.nachbar.get(*i).is_some_and(|n| *n)).map(|(_, (k, _))| {
        let mut d = [[0.0f32; 3]; 3];
        for c in 0..8 {
            let w = u[*k as usize + v[c]];
            for a in 0..3 {
                let z = if c >> a & 1 == 1 { 0.25 } else { -0.25 };
                (0..3).for_each(|i| d[i][a] += w[i] * z);
            }
        }
        let spur = l * (d[0][0] + d[1][1] + d[2][2]);
        let q = |a: usize, b: usize| if a == b { spur + 2.0 * m * d[a][a] } else { m * (d[a][b] + d[b][a]) };
        let (x, y, z) = (q(0, 0), q(1, 1), q(2, 2));
        (0.5 * ((x - y).powi(2) + (y - z).powi(2) + (z - x).powi(2))
            + 3.0 * (q(0, 1).powi(2) + q(1, 2).powi(2) + q(0, 2).powi(2))).sqrt()
    }).collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_unstable_by(f32::total_cmp);
    // Verschiebungen sind mit E·h skaliert, Dehnung = Verschiebung / h
    s[(s.len() - 1) * 995 / 1000] / (g.r.h * g.r.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kern::tests::quader;

    fn seite(n: &Netz, f: impl Fn(V) -> bool) -> Vec<usize> { (0..n.d.len()).filter(|i| f(n.mitte(*i))).collect() }

    fn arm(anteil: f32) -> (Netz, Formauftrag) {
        let teil = quader([0.0; 3], [100.0, 20.0, 40.0]);
        let a = Formauftrag {
            fest: seite(&teil, |p| p[0] < 0.01),
            lasten: vec![Last { flaechen: seite(&teil, |p| p[0] > 99.9), kraft: [0.0, 0.0, -100.0] }],
            halten: Vec::new(), rand: 2.0, anteil, dicke: 4.0, gleich: [false, true, false],
            elemente: 12_000, runden: 30, e_modul: 2000.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3),
        };
        (teil, a)
    }

    #[test]
    fn kragarm_wird_leicht_und_bleibt_steif() {
        let (teil, a) = arm(0.4);
        let t = std::time::Instant::now();
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        let v = f.netz.volumen() / teil.volumen();
        println!("{:?}: {:.1} %, {} Dreiecke, cg {}, lose {}, voll {:.4} mm, Form {:?}", t.elapsed(), 100.0 * v, f.netz.d.len(), f.cg, f.lose, f.voll, f.werte);
        assert!(f.netz.geschlossen() && f.lose == 0 && f.cg < 900);
        assert!((v - 0.4).abs() < 0.03);
        // Balkentheorie fürs volle Teil: F L³ / 3 E I plus Schub
        let soll = 100.0 * 1e6 / (3.0 * 2000.0 * 20.0 * 64000.0 / 12.0) + 1.2 * 100.0 * 100.0 * 2.66 / (2000.0 * 800.0);
        assert!((f.voll / soll - 1.0).abs() < 0.08, "{} {soll}", f.voll);
        // Einfach gleichmäßig dünner (40 % Breite) wäre 2,5-mal so weich
        assert!(f.werte[0].0 < 2.1 * f.voll, "{:?}", f.werte);
        // Biegespannung voll: M/W = 10000/(20*1600/6) = 1,9 MPa; die Form liegt darüber, aber im Rahmen
        assert!(f.werte[0].1 > 1.5 && f.werte[0].1 < 8.0, "{:?}", f.werte);
    }

    /// Echtes Teil aus SolidCraft: GW_NETZ=netz.json cargo test --release halterung -- --ignored --nocapture
    #[test]
    #[ignore]
    fn halterung() {
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("GW_NETZ").unwrap()).unwrap()).unwrap();
        let teil = Netz { p: serde_json::from_value(j["p"].clone()).unwrap(), d: serde_json::from_value(j["d"].clone()).unwrap() };
        let loch = |i: usize, x: f32, y: f32| teil.ecken(i).iter().all(|p| ((p[0] - x).hypot(p[1] - y) - 4.25).abs() < 0.03);
        let fest = (0..teil.d.len()).filter(|i| [9.0, 131.0].iter().any(|x| [10.0, 80.0].iter().any(|y| loch(*i, *x, *y)))).collect();
        let lager: Vec<usize> = (0..teil.d.len()).filter(|i| teil.ecken(*i).iter().all(|p| ((p[0] - 70.0).hypot(p[2] - 44.0) - 11.0).abs() < 0.03)).collect();
        let last = |kraft| Last { flaechen: lager.clone(), kraft };
        let elemente = std::env::var("GW_N").ok().and_then(|x| x.parse().ok()).unwrap_or(18_000);
        let a = Formauftrag {
            fest, lasten: vec![last([0.0, 0.0, 3000.0]), last([2500.0, 0.0, 0.0]), last([0.0, 1000.0, 0.0])], halten: Vec::new(),
            rand: 3.5, anteil: schalter("GW_ANTEIL", 0.22), dicke: schalter("GW_DICKE", 7.0), gleich: [true, true, false], elemente, runden: 30, e_modul: 70_000.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3),
        };
        let t = std::time::Instant::now();
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?}: {:.1} %, {} Dreiecke, cg {}, lose {}, voll {:.4} mm, Form {:?}", t.elapsed(), 100.0 * f.netz.volumen() / teil.volumen(), f.netz.d.len(), f.cg, f.lose, f.voll, f.werte);
        stl(&f.netz);
        // Kerben am Lochrand: größte Lücke zwischen Netzpunkten auf der scharfen Kante (Grad)
        for (x, y) in [(9.0, 10.0), (131.0, 80.0)] {
            let mut w: Vec<f32> = f.netz.p.iter().filter(|p| (p[2] - 12.0).abs() < 0.02 && ((p[0] - x).hypot(p[1] - y) - 4.25).abs() < 0.12)
                .map(|p| (p[1] - y).atan2(p[0] - x).to_degrees()).collect();
            w.sort_unstable_by(f32::total_cmp);
            let luecke = w.windows(2).map(|q| q[1] - q[0]).fold(w[0] + 360.0 - w[w.len() - 1], f32::max);
            println!("Lochrand: {} Punkte, größte Lücke {luecke:.0} Grad", w.len());
        }
    }

    fn schalter(n: &str, sonst: f32) -> f32 { std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(sonst) }

    /// Welligkeit: mittlerer Winkel (Grad) zwischen der Normale eines Dreiecks und dem Mittel
    /// seiner Umgebung (6 mm), nur an freien Flächen.
    fn wellen(n: &Netz, frei: impl Fn(V) -> bool) -> f32 {
        use crate::kern::{dot, sub};
        let q: Vec<(V, V)> = (0..n.d.len()).map(|i| (n.mitte(i), n.normale(i))).filter(|x| frei(x.0)).collect();
        let mut s = 0.0;
        let mut z = 0.0;
        for (m, a) in q.iter().step_by(23) {
            let mut w = [0.0f32; 3];
            q.iter().filter(|(p, b)| { let d = sub(*p, *m); dot(d, d) < 9.0 && dot(*a, *b) > 0.3 }).for_each(|(_, b)| (0..3).for_each(|k| w[k] += b[k]));
            let l = dot(w, w).sqrt().max(1e-9);
            s += (dot(*a, w) / l).clamp(-1.0, 1.0).acos().powi(2);
            z += 1.0;
        }
        (s / z as f32).sqrt().to_degrees()
    }

    /// GW_NETZ=konsole.json: Block 80x50x80 mit Bohrung, Rückwand fest, Last nach unten
    #[test]
    #[ignore]
    fn konsole() {
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("GW_KONSOLE").unwrap()).unwrap()).unwrap();
        let teil = Netz { p: serde_json::from_value(j["p"].clone()).unwrap(), d: serde_json::from_value(j["d"].clone()).unwrap() };
        let bohrung = |p: V| (p[0] - 20.0).hypot(p[1] - 25.0);
        let a = Formauftrag {
            fest: seite(&teil, |p| p[0] > 79.9),
            lasten: vec![Last { flaechen: (0..teil.d.len()).filter(|i| teil.ecken(*i).iter().all(|p| (bohrung(*p) - 12.0).abs() < 0.03)).collect(), kraft: [0.0, 0.0, -500.0] }],
            halten: Vec::new(), rand: schalter("GW_RAND", 4.0), anteil: schalter("GW_ANTEIL", 0.3), dicke: schalter("GW_DICKE", 6.0), gleich: [false; 3],
            elemente: schalter("GW_N", 50_000.0) as usize, runden: schalter("GW_RUNDEN", 42.0) as usize, e_modul: 2800.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3),
        };
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        let frei = |p: V| bohrung(p) > 17.5 && p[0] < 74.0 && p[1] > 0.5 && p[1] < 49.5 && p[2] > 0.5 && p[2] < 79.5;
        println!("Wellen {:.2} Grad, {:.1} %, lose {}, dicht {}, {} Dreiecke, {:?}", wellen(&f.netz, frei), 100.0 * f.netz.volumen() / teil.volumen(), f.lose, f.netz.geschlossen(), f.netz.d.len(), f.werte);
        stl(&f.netz);
    }

    fn stl(netz: &Netz) {
        if let Ok(z) = std::env::var("GW_STL") {
            let mut b = vec![0u8; 80];
            b.extend((netz.d.len() as u32).to_le_bytes());
            for i in 0..netz.d.len() {
                netz.normale(i).iter().chain(netz.ecken(i).iter().flatten()).for_each(|x| b.extend(x.to_le_bytes()));
                b.extend([0, 0]);
            }
            std::fs::write(z, b).unwrap();
        }
    }

    /// Beim Quader ohne Deckel als Auswahl: der Deckel ist kein Lochboden (Außenecke),
    /// beim umgestülpten Quader (ein Hohlraum) schon.
    #[test]
    fn lochboden_erkennen() {
        let mut teil = quader([0.0; 3], [10.0, 10.0, 10.0]);
        let wand = seite(&teil, |p| p[2] > 0.01 && p[2] < 9.99);
        assert!(teil.boeden(&wand).is_empty());
        teil.umdrehen();
        assert_eq!(teil.boeden(&wand).len(), 4);
    }

    #[test]
    fn zu_viel_rand_gibt_klare_meldung() {
        let (teil, mut a) = arm(0.1);
        a.rand = 10.0;
        assert!(a.bauen(&teil, |_, _| ()).is_err());
    }
}
