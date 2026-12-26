//! Generatives Design: Topologieoptimierung im Bauteil.
//!
//! Das Bauteil wird in Würfel zerlegt. Jeder bekommt eine Dichte; Runde für Runde wandert
//! Material dorthin, wo es die Kräfte am steifsten trägt (SIMP mit Dichtefilter und
//! Projektion). Aus der Dichte entsteht zuletzt eine glatte Oberfläche; Bohrungen und
//! Außenflächen kommen dabei wieder genau vom Original.

use crate::bau::{Felder, Fein, kruemel};
use crate::druck::Druck;
use crate::farbe::Belastung;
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
    /// Entlang dieser Achse überall gleich, wie aus einer Platte ausgeschnitten
    pub durch: Option<usize>,
    /// Druckplatte: Achse und ob sie am hohen Ende liegt
    pub druck: Option<(usize, bool)>,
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
    /// Wie viel vom Zeit- und Rechenbudget weg ist (0..1)
    pub verbraucht: fn() -> f32,
    /// Bei der Suche nach der leichtesten Form: ein Riss heißt dort einfach „zu wenig Material“. Einen
    /// zweiten Anlauf gibt es dann nur, wenn eine gewählte Stelle nicht angebunden ist
    pub sucht: bool,
    /// Runde, kräftige Formen: gesucht wird genau das, was später gebaut wird. Außerhalb des Bauraums zählt
    /// als leer (Kanten werden rund, dünne Wände lohnen sich nicht), der feste Rand als voll (Streben
    /// laufen mit Kehlen hinein statt kurz davor zu enden)
    pub rund: bool,
}

/// Eine zusammenhängende gewählte Stelle: Befestigung oder „Außerdem stehen lassen“
struct Gruppe {
    dreiecke: Vec<usize>,
    /// Würfel daran und deren erste Knoten
    wuerfel: Vec<usize>,
    knoten: Vec<u32>,
    fest: bool,
}

/// Mit so viel der größten Kraft wird eine sonst unnötige Befestigung im zweiten Anlauf belastet
const ANBINDEN: f32 = 0.12;

pub struct Form {
    pub netz: Netz,
    pub lose: usize,
    /// Rechenwürfel (mm)
    pub schritt: f32,
    /// Je Lastfall: so weit gibt die Kraftstelle nach (mm) und Vergleichsspannung (MPa), Richtwerte
    pub werte: Vec<(f32, f32)>,
    /// Je Lastfall: Zug und Schub zwischen den Druckschichten (MPa) und das Vielfache der Last, bei dem
    /// etwas wegknickt (unendlich = gar nicht)
    pub zusatz: Vec<(f32, f32)>,
    /// Dasselbe beim vollen Teil (mm)
    pub voll: f32,
    /// Dünne Streben sind auf dem Weg zur fertigen Form abgerissen: zu wenig Material für diese Strebendicke
    pub gerissen: bool,
    /// Wo die Kraft durchs Teil läuft
    pub belastung: Belastung,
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
    /// So weit gibt das Ergebnis der Formsuche nach (mm), noch mit Zwischentönen
    pub gesucht: f32,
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
/// Breite des letzten Weichzeichnens bei überall gleicher Dicke, in Strebendicken: mehr löscht dünne Streben
const BREIT: f32 = 0.7;
const KLAR: f32 = 4.0;
/// Ausrundung bei überall gleicher Dicke, in Strebendicken
const KEHLE: f32 = 0.5;

/// Hängt jeder belastete Würfel über Würfel aus Material (Fläche an Fläche) an einer Befestigung?
/// Die leeren Würfel rechnen mit einem Rest Steifigkeit mit; bei Stahl trägt der sonst scheinbar über
/// eine Lücke hinweg.
fn zusammen(g: &Gitternetz, da: &[bool], fest: &[bool], lasten: &[U]) -> bool {
    let v = ecken(g.r.n);
    let e = erreicht(g, da, |k| fest[k]);
    (0..da.len()).filter(|k| da[*k] && !e[*k]).all(|k| v.iter().all(|e| lasten.iter().all(|f| f[g.knoten[k] as usize + e] == [0.0; 3])))
}

/// Welche Würfel aus Material hängen Fläche an Fläche an einem mit einem Knoten aus `start`?
fn erreicht(g: &Gitternetz, da: &[bool], start: impl Fn(usize) -> bool) -> Vec<bool> {
    let (n, v) = (g.r.n, ecken(g.r.n));
    let mut nummer = vec![u32::MAX; g.r.anzahl()];
    g.aktiv.iter().zip(da).enumerate().filter(|x| *x.1.1).for_each(|(k, (i, _))| nummer[*i as usize] = k as u32);
    let mut erreicht = vec![false; da.len()];
    let mut stapel: Vec<usize> = (0..da.len()).filter(|k| da[*k] && v.iter().any(|e| start(g.knoten[*k] as usize + e))).collect();
    stapel.iter().for_each(|k| erreicht[*k] = true);
    while let Some(k) = stapel.pop() {
        let i = g.aktiv[k] as usize;
        let c = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
        for (a, s) in [1, n[0], n[0] * n[1]].into_iter().enumerate() {
            for j in [(c[a] > 0).then(|| i - s), (c[a] + 1 < n[a]).then_some(i + s)].into_iter().flatten() {
                if nummer[j] != u32::MAX && !erreicht[nummer[j] as usize] {
                    erreicht[nummer[j] as usize] = true;
                    stapel.push(nummer[j] as usize);
                }
            }
        }
    }
    erreicht
}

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
        let mut stehen = an_flaeche(&self.gehalten(teil), self.rand.max(1.2 * h));
        if let Some(a) = self.durch {
            // Auch der Rand um gewählte Flächen geht ganz hindurch
            let s = [1, n[0], n[0] * n[1]][a];
            let saeule = |i: u32| { let i = i as usize; i - i / s % n[a] * s };
            let mut voll = vec![false; r.anzahl()];
            aktiv.iter().zip(&stehen).filter(|x| *x.1).for_each(|(i, _)| voll[saeule(*i)] = true);
            aktiv.iter().zip(&mut stehen).for_each(|(i, x)| *x = voll[saeule(*i)]);
        }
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
        let mut loeser = Loeser::neu(n, &g.knoten, fest.clone());
        let start = ((self.anteil - bleibt) / (1.0 - bleibt)).clamp(0.02, 1.0);
        let start: Vec<f32> = g.stehen.iter().map(|s| if *s { 1.0 } else { start }).collect();
        let gruppen = self.gruppen(teil, &g);
        // `frage`: womit gesucht wird, wenn es nicht das Eigentliche ist (Festhaltungen, Kräfte)
        let mut einmal = |frage: Option<(Vec<bool>, Vec<U>)>, melden: &dyn Fn(f32, &str)| -> Result<(Form, Vec<usize>, bool), String> {
            let mut u: Vec<U> = lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
            let ziel = self.anteil * m as f32;
            let runde = |t: f32, was: &str| melden(0.05 + 0.8 * t, was);
            let lauf = match frage {
                None => self.optimieren(&g, &mut loeser, &lasten, &mut u, start.clone(), ziel, false, &runde)?,
                Some((fest, lasten)) => {
                    let mut u: Vec<U> = lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
                    self.optimieren(&g, &mut Loeser::neu(n, &g.knoten, fest), &lasten, &mut u, start.clone(), ziel, true, &runde)?
                }
            };
            let (feld, voll, gesucht, mut cg) = (lauf.feld, lauf.voll, lauf.gesucht, lauf.cg);
            melden(0.86, &tx!("Glatte Form erzeugen", "Building the smooth shape"));
            let (netz, lose, grenze) = self.haut(teil, &g, &feld)?;
            melden(0.92, &tx!("Fertige Form nachrechnen", "Checking the finished shape"));
            // Nachrechnen mit der fertigen Form: jeder Würfel ist da oder nicht
            let da: Vec<bool> = g.aktiv.iter().zip(&g.stehen).map(|(i, s)| {
                let i = *i as usize;
                *s || weich(&r, &feld, r.ort(i % n[0], i / n[0] % n[1], i / (n[0] * n[1]))) > grenze
            }).collect();
            let (haelt, mut verloren) = self.netz_haelt(teil, &g, &netz, lose, &gruppen);
            let offen = !haelt || !zusammen(&g, &da, &fest, &lasten);
            let von_kraft = erreicht(&g, &da, |k| lasten.iter().any(|f| f[k] != [0.0; 3]));
            verloren.extend((0..gruppen.len()).filter(|i| !gruppen[*i].wuerfel.iter().any(|w| von_kraft[*w])));
            verloren.sort_unstable();
            verloren.dedup();
            let werte = self.nachrechnen(&g, &mut loeser, &lasten, &mut u, &da, &mut cg);
            // Platten ohne Angabe liegen beim Drucken flach
            let zusatz = self.zusatz(&g, &loeser, &u, &da, self.druck.map(|d| d.0).or(self.durch));
            // Viel weicher als gesucht: hängt höchstens noch an einem Faden
            let gerissen = offen || !verloren.is_empty() || werte.iter().any(|w| w.0 > 1.6 * gesucht);
            let belastung = Belastung::neu(&g, &u, &da);
            Ok((Form { belastung, netz, lose, schritt: r.h, werte, zusatz, voll, gerissen, cg, verzweigt: false }, verloren, offen))
        };
        let vorher = (self.verbraucht)();
        let (mut form, verloren, offen) = einmal(None, &|t, was| melden(t, was))?;
        let jetzt = (self.verbraucht)();
        // Gerissen: noch einmal, wenn dafür sicher Zeit ist. Klappt es wieder nicht, bleibt die bessere
        if form.gerissen && (!self.sucht || !offen && !verloren.is_empty()) && jetzt + 1.6 * (jetzt - vorher) < 0.93 {
            let was = tx!("Verbindung fehlt, zweiter Anlauf", "Connection missing, second try");
            if let Ok((neu, neu_verloren, neu_offen)) = einmal(Some(self.anbinden(ecken(n), &fest, &lasten, &gruppen, &verloren)), &|t, _| melden(0.93 + 0.06 * t, &was)) {
                let weg = |f: &Form| f.werte.iter().map(|w| w.0).fold(0.0, f32::max);
                if (neu_offen, neu_verloren.len(), weg(&neu)) < (offen, verloren.len(), weg(&form)) { form = neu }
            }
        }
        Ok(form)
    }

    /// Die gewählten Stellen, an denen Material hängen muss: zusammenhängende Flächen je einmal
    fn gruppen(&self, teil: &Netz, g: &Gitternetz) -> Vec<Gruppe> {
        let mut alle = Vec::new();
        for (wahl, fest) in [(&self.fest, true), (&self.halten, false)] {
            let mut an: std::collections::HashMap<u32, Vec<usize>> = std::collections::HashMap::new();
            wahl.iter().for_each(|i| teil.d[*i].iter().for_each(|k| an.entry(*k).or_default().push(*i)));
            let mut offen: std::collections::HashSet<usize> = wahl.iter().copied().collect();
            for i in wahl {
                if !offen.remove(i) { continue }
                let mut dreiecke = vec![*i];
                let mut z = 0;
                while z < dreiecke.len() {
                    for k in teil.d[dreiecke[z]] {
                        for j in &an[&k] { if offen.remove(j) { dreiecke.push(*j) } }
                    }
                    z += 1;
                }
                let d = g.r.abstand(&dreiecke.iter().map(|i| teil.ecken(*i)).collect::<Vec<_>>()).0;
                let wuerfel: Vec<usize> = (0..g.aktiv.len()).filter(|k| d[g.aktiv[*k] as usize] < 0.9 * g.r.h).collect();
                if !wuerfel.is_empty() {
                    let knoten = wuerfel.iter().map(|w| g.knoten[*w]).collect();
                    alle.push(Gruppe { dreiecke, wuerfel, knoten, fest });
                }
            }
        }
        alle
    }

    /// Eine Befestigung, die für die Kräfte kaum gebraucht wird, bindet die Formsuche nicht an. Sie wird
    /// dafür losgelassen und selbst mit einem Teil der Kraft belastet: dann braucht sie eine Strebe.
    fn anbinden(&self, v: [usize; 8], fest: &[bool], lasten: &[U], gruppen: &[Gruppe], verloren: &[usize]) -> (Vec<bool>, Vec<U>) {
        let mut frei = fest.to_vec();
        let mut mehr = lasten.to_vec();
        let staerke = |k: &V| k.iter().map(|x| x * x).sum::<f32>();
        let kraft = self.lasten.iter().map(|l| l.kraft).max_by(|a, b| staerke(a).total_cmp(&staerke(b))).unwrap_or([0.0; 3]);
        for i in verloren {
            let q = &gruppen[*i];
            let mut knoten: Vec<usize> = q.knoten.iter().flat_map(|k| v.iter().map(move |e| *k as usize + e)).filter(|k| !q.fest || fest[*k]).collect();
            knoten.sort_unstable();
            knoten.dedup();
            let mut f: U = vec![[0.0; 3]; fest.len()];
            knoten.iter().for_each(|k| f[*k] = kraft.map(|x| ANBINDEN * x / knoten.len() as f32));
            if knoten.is_empty() { continue }
            knoten.iter().for_each(|k| frei[*k] = false);
            mehr.push(f);
        }
        if frei.contains(&true) { (frei, mehr) } else { (fest.to_vec(), lasten.to_vec()) }
    }

    /// Hängt in der fertigen Oberfläche jedes Stück, an dem eine Kraft angreift, an einer Befestigung?
    /// Dazu die Gruppen, die fehlen oder an keinem belasteten Stück hängen.
    fn netz_haelt(&self, teil: &Netz, g: &Gitternetz, netz: &Netz, lose: usize, gruppen: &[Gruppe]) -> (bool, Vec<usize>) {
        let r = &g.r;
        let nah = |f: &[usize]| -> Vec<bool> {
            let d = r.abstand(&f.iter().map(|i| teil.ecken(*i)).collect::<Vec<_>>()).0;
            // Außen liegt die nächste Würfelmitte bis zu 0,8 Würfel weg. Der feste Rand ist überall
            // dicker als diese Schwelle, fremde Stücke kommen also nicht so nah heran
            netz.p.iter().map(|p| r.lesen(&d, *p) < 1.1 * r.h).collect()
        };
        let fest = nah(&self.fest);
        let lasten: Vec<Vec<bool>> = self.lasten.iter().map(|l| nah(&l.flaechen)).collect();
        // Mit einem ganzen Rand wegfallen darf auch nichts
        let da = fest.contains(&true) && lasten.iter().all(|l| l.contains(&true));
        let punkte: Vec<Vec<bool>> = gruppen.iter().map(|q| nah(&q.dreiecke)).collect();
        if !da || lose == 0 { return (da, (0..gruppen.len()).filter(|i| !punkte[*i].contains(&true)).collect()) }
        let mut chef: Vec<u32> = (0..netz.p.len() as u32).collect();
        let finde = |chef: &mut [u32], mut i: u32| {
            while chef[i as usize] != i {
                chef[i as usize] = chef[chef[i as usize] as usize];
                i = chef[i as usize];
            }
            i
        };
        for t in &netz.d {
            for k in [1, 2] {
                let (a, b) = (finde(&mut chef, t[0]), finde(&mut chef, t[k]));
                chef[a as usize] = b;
            }
        }
        let stueck: Vec<u32> = (0..netz.p.len() as u32).map(|i| finde(&mut chef, i)).collect();
        let mut haelt = vec![false; netz.p.len()];
        fest.iter().zip(&stueck).filter(|x| *x.0).for_each(|(_, s)| haelt[*s as usize] = true);
        let mut zieht = vec![false; netz.p.len()];
        lasten.iter().for_each(|l| l.iter().zip(&stueck).filter(|x| *x.0).for_each(|(_, s)| zieht[*s as usize] = true));
        (lasten.iter().all(|l| l.iter().zip(&stueck).all(|(l, s)| !l || haelt[*s as usize])),
            (0..gruppen.len()).filter(|i| !punkte[*i].iter().zip(&stueck).any(|(p, s)| *p && zieht[*s as usize])).collect())
    }

    /// Je Lastfall Nachgeben und Spannung, wenn nur die Würfel `da` aus Material sind.
    pub fn nachrechnen(&self, g: &Gitternetz, loeser: &mut Loeser, lasten: &[U], u: &mut [U], da: &[bool], cg: &mut usize) -> Vec<(f32, f32)> {
        loeser.setzen(&g.steif(da.iter().map(|d| if *d { 1.0 } else { self.leer.1 }).collect()));
        lasten.iter().zip(u).map(|(f, u)| {
            *cg += loeser.loesen(f, u, 2e-3, self.schritte.max(200)).0;
            (nachgeben(f, u) / (self.e_modul * g.r.h), spannung(g, u, da))
        }).collect()
    }

    /// Gleich nach `nachrechnen`: Belastung zwischen den Schichten (`stapel` = Achse, in der sie
    /// gestapelt sind, sonst zählt die schlimmste Richtung) und Sicherheit gegen Knicken.
    pub fn zusatz(&self, g: &Gitternetz, loeser: &Loeser, u: &[U], da: &[bool], stapel: Option<usize>) -> Vec<(f32, f32)> {
        u.iter().map(|u| {
            let s: Vec<[f32; 6]> = da.iter().enumerate().map(|(i, d)| if *d && !g.nachbar.get(i).is_some_and(|n| *n) { zug(g, u, i) } else { [0.0; 6] }).collect();
            let m = loeser.knicken(&s, 80) as f32;
            (fast_hoechste(g, da, |i| schicht(&s[i], stapel)), if m > 0.0 { self.e_modul * g.r.h * g.r.h / m } else { f32::INFINITY })
        }).collect()
    }

    /// Verteilt `ziel` Würfel Material ab der Startverteilung `x`.
    #[allow(clippy::too_many_arguments)]
    pub fn optimieren(&self, g: &Gitternetz, loeser: &mut Loeser, lasten: &[U], u: &mut [U], mut x: Vec<f32>, ziel: f32, ehrlich: bool, melden: &dyn Fn(f32, &str)) -> Result<Lauf, String> {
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

        // Überall gleich dick: schmaler, sonst bleiben dünne Streben grau und reißen später ab
        let filter = if self.durch.is_some() { self.filter.min(0.5) } else { self.filter };
        let radius = (filter * self.dicke / r.h).max(1.6);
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
        // Der feste Rand färbt beim Weichzeichnen auf seine Nachbarn ab, in der fertigen Form fehlt
        // das. `ehrlich` lässt ihn dabei weg: die Suche sieht dann, was wirklich herauskommt
        let zaehlt = |x: &[f32]| -> Vec<f32> {
            if ehrlich && !self.rund { x.iter().zip(&g.stehen).map(|(x, s)| if *s { 0.0 } else { *x }).collect() } else { x.to_vec() }
        };
        let mut summe = filtern(&zaehlt(&vec![1.0; m]));
        summe.iter_mut().for_each(|s| *s = s.max(1e-6));
        if self.rund() {
            let je_achse = 1.0 + 2.0 * (1..).map(|i| 1.0 - i as f32 / radius).take_while(|w| *w > 0.0).sum::<f32>();
            summe.fill(je_achse.powi(3));
        }
        let mut dichte = x.clone();
        let druck = self.druck.map(|(a, oben)| Druck::neu(g, a, oben));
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
            let mut glatt: Vec<f32> = filtern(&zaehlt(&x)).iter().zip(&summe).map(|(f, s)| f / s).collect();
            self.durchziehen(g, &mut glatt);
            // Gewünschte Dichte vor dem Druckfilter; `dichte` ist die danach
            let wunsch: Vec<f32> = if druck.is_some() {
                (0..m).map(|i| if g.stehen[i] { 1.0 } else { projektion(glatt[i]).clamp(0.0, 1.0) }).collect()
            } else {
                Vec::new()
            };
            let kette = |d: &dyn Fn(usize) -> f32| -> Vec<f32> {
                let mut q: Vec<f32> = (0..m).map(d).collect();
                if let Some(druck) = &druck {
                    druck.zurueck(&wunsch, &dichte, &mut q);
                }
                q.iter_mut().enumerate().for_each(|(i, q)| *q = if g.stehen[i] { 0.0 } else { *q * steigung(glatt[i]) });
                self.durchziehen(g, &mut q);
                q.iter_mut().zip(&summe).for_each(|(q, s)| *q /= s);
                filtern(&q)
            };
            let (mut dc, mut dv) = (kette(&|i| dc[i]), kette(&|_| 1.0));
            self.spiegeln(g, &mut dc);
            self.spiegeln(g, &mut dv);
            self.durchziehen(g, &mut dc);
            self.durchziehen(g, &mut dv);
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
                let mut f = filtern(&zaehlt(&neu));
                f.iter_mut().zip(&summe).for_each(|(f, s)| *f /= s);
                self.durchziehen(g, &mut f);
                let mut v = 0.0;
                for i in 0..m {
                    dichte[i] = if g.stehen[i] { 1.0 } else { projektion(f[i]).clamp(0.0, 1.0) };
                    v += dichte[i];
                }
                if let Some(druck) = &druck {
                    druck.vor(&mut dichte);
                    v = dichte.iter().sum();
                }
                if v > ziel { a = l } else { b = l }
            }
            x = neu;
        }

        let gesucht = lasten.iter().zip(u.iter()).map(|(f, u)| nachgeben(f, u) / (self.e_modul * r.h)).fold(0.0, f32::max);
        if self.rund() {
            let mut feld = voll_raster(&x);
            zelt(&mut feld, n, radius);
            feld.iter_mut().for_each(|f| *f /= summe[0]);
            if let Some(druck) = &druck {
                // Zwischentöne vorher trennen, sonst zieht der Druckfilter daraus dünne Fäden
                let klar = |f: f32| 0.5 + 0.5 * (4.0 * (f - 0.5)).tanh() / 2.0f32.tanh();
                let mut d: Vec<f32> = g.aktiv.iter().zip(&g.stehen).map(|(i, s)| if *s { 1.0 } else { klar(feld[*i as usize]) }).collect();
                druck.vor(&mut d);
                g.aktiv.iter().zip(d).for_each(|(i, d)| feld[*i as usize] = d);
                feld = self.auffuellen(g, feld);
                zelt(&mut feld, n, 2.0);
                feld.iter_mut().for_each(|x| *x /= 8.0);
            }
            return Ok(Lauf { dichte, feld, voll, gesucht, cg });
        }
        // Ohne die Würfel um die gewählten Flächen: deren Stufen sollen nicht durchscheinen, der
        // Rand kommt gleich genau dazu. Die Streben werden dafür in ihn hinein verlängert.
        let frei: Vec<f32> = g.stehen.iter().map(|s| if *s { 0.0 } else { 1.0 }).collect();
        // Überall gleich dick: hier gibt es keine Riefen auf den Flächen, und nur mit der wirklich
        // gerechneten Dichte bleiben dünne Streben verbunden
        let quelle = if self.durch.is_some() { &dichte } else { &x };
        let nur: Vec<f32> = quelle.iter().zip(&frei).map(|(x, f)| x * f).collect();
        let mut feld: Vec<f32> = filtern(&nur).iter().zip(filtern(&frei)).map(|(a, b)| {
            // Bewusst ohne die steile Projektion der Rechnung: sie macht Treppen, die als Riefen
            // auf den Flächen zu sehen wären
            if b > 1e-4 { a / b } else { 0.0 }
        }).collect();
        if let Some(druck) = &druck {
            feld.iter_mut().zip(&g.stehen).filter(|x| *x.1).for_each(|(f, _)| *f = 1.0);
            druck.vor(&mut feld);
        }
        if self.durch.is_some() {
            feld.iter_mut().zip(&dichte).zip(&g.stehen).filter(|x| !*x.1).for_each(|((f, d), _)| *f = *d);
        }
        self.durchziehen(g, &mut feld);
        if self.durch.is_some() {
            // Zwischentöne etwas trennen, sonst verschwinden dünne Streben beim Weichzeichnen
            #[cfg(test)]
            let b = std::env::var("GW_KLAR").ok().and_then(|x| x.parse().ok()).unwrap_or(KLAR);
            #[cfg(not(test))]
            let b = KLAR;
            // Mitte dort, wo genau die gewünschte Menge darüber liegt
            let mut w: Vec<f32> = feld.iter().zip(&g.stehen).filter(|x| !*x.1).map(|x| *x.0).collect();
            let platz = ((ziel - steht).max(0.0) as usize).min(w.len().saturating_sub(1));
            let mitte = if w.is_empty() { 0.5 } else { w.select_nth_unstable_by(platz, |a, b| b.total_cmp(a)).1.clamp(0.1, 0.7) };
            let (u, o) = ((-b * mitte).tanh(), (b * (1.0 - mitte)).tanh());
            feld.iter_mut().for_each(|f| *f = ((b * (*f - mitte)).tanh() - u) / (o - u));
        }
        let mut feld = self.auffuellen(g, voll_raster(&feld));
        // Einmal über die Nachbarn mitteln (Summe der Zeltgewichte: 2 je Achse)
        if self.durch.is_some() || self.druck.is_some() {
            // Bei Platten etwas breiter, denn dort sieht man jede Welle als Kante auf der flachen Seite. Am Rand
            // des Kastens fehlen Nachbarn: durch das teilen, was wirklich da war, sonst wird die
            // Form an ihren Außenflächen dünner und bekommt Mulden
            #[cfg(test)]
            let breit = std::env::var("GW_BREIT").ok().and_then(|x| x.parse().ok()).unwrap_or(BREIT);
            #[cfg(not(test))]
            let breit = BREIT;
            let breit = if self.durch.is_some() { (breit * self.dicke / r.h).clamp(1.2, 3.0) } else { 2.0 };
            let mut da = vec![1.0; feld.len()];
            zelt(&mut da, n, breit);
            zelt(&mut feld, n, breit);
            feld.iter_mut().zip(da).for_each(|(x, d)| *x /= d);
        } else {
            zelt(&mut feld, n, 2.0);
            feld.iter_mut().for_each(|x| *x /= 8.0);
        }
        Ok(Lauf { dichte, feld, voll, gesucht, cg })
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

    /// Überall gleich dicke Formen haben ihre eigene Rundung
    fn rund(&self) -> bool { self.rund && self.durch.is_none() }

    /// Radius, mit dem der Umriss überall gleich dicker Formen ausgerundet wird (mm)
    fn radius(&self) -> f32 {
        #[cfg(test)]
        let mal = std::env::var("GW_KEHLE").ok().and_then(|x| x.parse().ok()).unwrap_or(KEHLE);
        #[cfg(not(test))]
        let mal = KEHLE;
        mal * self.dicke
    }

    /// Mittelt Werte entlang der Achse `durch` über alle freien Würfel einer Säule.
    fn durchziehen(&self, g: &Gitternetz, f: &mut [f32]) {
        let Some(a) = self.durch else { return };
        let n = g.r.n;
        let schritt = [1, n[0], n[0] * n[1]][a];
        // Erster Würfel der Säule als ihre Nummer
        let saeule = |i: u32| { let i = i as usize; i - i / schritt % n[a] * schritt };
        let mut s = vec![(0.0f32, 0.0f32); g.r.anzahl()];
        for ((i, x), _) in g.aktiv.iter().zip(f.iter()).zip(&g.stehen).filter(|x| !*x.1) {
            let s = &mut s[saeule(*i)];
            *s = (s.0 + x, s.1 + 1.0);
        }
        for ((i, x), _) in g.aktiv.iter().zip(f.iter_mut()).zip(&g.stehen).filter(|x| !*x.1) {
            let s = s[saeule(*i)];
            *x = s.0 / s.1;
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
        let mut grenze = werte.select_nth_unstable_by(platz, |a, b| b.total_cmp(a)).1.clamp(0.1, 0.7);
        if self.rund() { grenze = grenze.clamp(0.45, 0.55) }
        // Dichte grob in Millimeter umgerechnet, damit sie sich mit Abständen vergleichen lässt
        let roh = |grenze: f32, p: V, halten: f32| {
            // Weich verbunden: gibt Kehlen, wo Streben in den Rand laufen
            let (a, b, k) = ((grenze - weich(&g.r, feld, p)) * 3.0 * g.r.h, halten - self.rand, g.r.h);
            let q = (k - (a - b).abs()).max(0.0);
            a.min(b) - q * q / (4.0 * k)
        };
        let kehle = self.durch.map(|achse| {
            let neu = |grenze: f32| Kehle::neu(&f, achse, self.radius(), (teil.kasten(), 2.2 * g.r.h, self.rand), &|p, halten| roh(grenze, p, halten));
            // Rundungen und gerade Enden ändern die Menge: die Grenze so nachstellen, dass sie wieder
            // stimmt. Zu wenig Material hieße abgerissene Streben
            let (mut a, mut b) = (0.1, 0.8);
            for _ in 0..7 {
                if neu(grenze).anteil > self.anteil { a = grenze } else { b = grenze }
                grenze = 0.5 * (a + b);
            }
            neu(grenze)
        });
        drop(werte);
        let weite = 1.5 * g.r.h;
        let stoff = |p: V, tief: f32, halten: f32, _: f32| {
            if self.rund() {
                // Weich mit der Außenfläche geschnitten: keine harte, ausgefranste Kante
                let a = roh(grenze, p, halten);
                let q = (weite - (a - tief).abs()).max(0.0);
                return a.max(tief) + q * q / (4.0 * weite);
            }
            kehle.as_ref().map_or_else(|| roh(grenze, p, halten), |k| k.lesen(p))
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

/// Rundungen für überall gleich dicke Formen: als rollte außen eine Scheibe am Umriss entlang.
/// Wohin sie nicht kommt (spitze Ecken, Absätze, winzige Löcher), wird Material aufgefüllt.
struct Kehle {
    achse: usize,
    o: [f32; 2],
    h: f32,
    n: [usize; 2],
    /// Abstand zum gerundeten Umriss, innen negativ
    f: Vec<f32>,
    /// Fläche der Form als Anteil an der des Bauraums
    anteil: f32,
}

/// Der Dichtefilter kennt außerhalb des Bauraums nichts und biegt jeden Umriss auf den letzten
/// Millimetern senkrecht zur Kante: ein kleiner Absatz. Hier läuft er stattdessen so weiter, wie
/// er in der Tiefe `zone` bis `2 zone` ankommt. `kante` und `zone` in Rasterschritten.
fn gerade_bis_zur_kante(f: &mut [f32], fest: &[bool], n: [usize; 2], quer: usize, (kante, oben): (f32, bool), zone: f32) {
    let laengs = 1 - quer;
    let (s, z) = ([1, n[0]][laengs], [1, n[0]][quer]);
    // Übergänge einer Zeile: (Ort, Material liegt dahinter)
    let zeile = |f: &[f32], j: usize| -> Vec<(f32, bool)> {
        (0..n[laengs] - 1).filter_map(|i| {
            let (a, b) = (f[i * s + j * z], f[(i + 1) * s + j * z]);
            ((a < 0.0) != (b < 0.0)).then(|| (i as f32 + a / (a - b), b < 0.0))
        }).collect()
    };
    let nah = |l: &[(f32, bool)], (ort, art): (f32, bool), weit: f32| {
        l.iter().filter(|x| x.1 == art && (x.0 - ort).abs() < weit).min_by(|a, b| (a.0 - ort).abs().total_cmp(&(b.0 - ort).abs())).copied()
    };
    // Zeile in der Tiefe t und ihre genaue Tiefe
    let tief = |t: f32| if oben { (kante - t).floor() } else { (kante + t).ceil() };
    let (j1, j2) = (tief(zone), tief(2.0 * zone));
    if j1 < 0.0 || j2 < 0.0 || j1.max(j2) >= n[quer] as f32 {
        return;
    }
    let innen = zeile(f, j2 as usize);
    for start in zeile(f, j1 as usize) {
        let Some(vor) = nah(&innen, start, 2.5 * zone) else { continue };
        let m = (start.0 - vor.0) / (j1 - j2).abs();
        // Vorzeichen: Material liegt auf der Seite `v`
        let v = if start.1 { 1.0 } else { -1.0 };
        let mut spur = start;
        let mut neu = Vec::new();
        let schritte = (j1 - tief(0.0)).abs() as usize;
        let mut geht = true;
        for d in 1..=schritte + 3 {
            let j = (if oben { j1 + d as f32 } else { j1 - d as f32 }) as usize;
            if j >= n[quer] {
                break;
            }
            let Some(q) = nah(&zeile(f, j), spur, zone.max(3.0)) else { geht = false; break };
            spur = q;
            let soll = start.0 + m * d as f32;
            let zuviel = (soll - q.0) * v;
            // Was viel weiter reicht, ist kein Absatz, sondern eine Strebe an der Kante entlang
            if zuviel > 3.0 * zone {
                geht = false;
                break;
            }
            if zuviel > 0.0 {
                neu.push((j, soll, zuviel));
            }
        }
        if !geht {
            continue;
        }
        let schraeg = (1.0 + m * m).sqrt();
        for (j, soll, zuviel) in neu {
            for i in 0..n[laengs] {
                let raus = (soll - i as f32) * v;
                let p = i * s + j * z;
                if raus > -2.0 && raus < zuviel + 1.5 && !fest[p] {
                    f[p] = f[p].max(raus / schraeg * 0.5);
                }
            }
        }
    }
}

/// Abstand zur Höhenlinie `f = wert`, positiv wo `f` größer ist; weiter weg als `max` genügt `max`.
fn hoehenlinie_abstand(f: &[f32], n: [usize; 2], wert: f32, h: f32, max: f32) -> Vec<f32> {
    let mut d = vec![max * max; f.len()];
    let weite = (max / h).ceil() as isize + 1;
    for j in 0..n[1] - 1 {
        for i in 0..n[0] - 1 {
            let z = i + n[0] * j;
            // Zwei Dreiecke je Kästchen, in jedem höchstens eine Strecke
            for ecken in [[(0, 0), (1, 0), (1, 1)], [(0, 0), (1, 1), (0, 1)]] {
                let w = ecken.map(|(x, y): (usize, usize)| f[z + x + n[0] * y] - wert);
                let mut s = [[0.0f32; 2]; 2];
                let mut zahl = 0;
                for k in 0..3 {
                    let l = (k + 1) % 3;
                    if (w[k] < 0.0) != (w[l] < 0.0) {
                        let q = w[k] / (w[k] - w[l]);
                        let (a, b) = (ecken[k], ecken[l]);
                        s[zahl] = [i as f32 + a.0 as f32 + q * (b.0 as f32 - a.0 as f32), j as f32 + a.1 as f32 + q * (b.1 as f32 - a.1 as f32)];
                        zahl += 1;
                    }
                }
                if zahl < 2 {
                    continue;
                }
                let v = [s[1][0] - s[0][0], s[1][1] - s[0][1]];
                let vv = (v[0] * v[0] + v[1] * v[1]).max(1e-12);
                for y in (j as isize - weite).max(0)..(j as isize + weite + 1).min(n[1] as isize) {
                    for x in (i as isize - weite).max(0)..(i as isize + weite + 1).min(n[0] as isize) {
                        let p = [x as f32 - s[0][0], y as f32 - s[0][1]];
                        let q = ((p[0] * v[0] + p[1] * v[1]) / vv).clamp(0.0, 1.0);
                        let e = [p[0] - q * v[0], p[1] - q * v[1]];
                        let d = &mut d[x as usize + n[0] * y as usize];
                        *d = d.min((e[0] * e[0] + e[1] * e[1]) * h * h);
                    }
                }
            }
        }
    }
    d.iter().zip(f).map(|(d, f)| d.sqrt().copysign(f - wert)).collect()
}

impl Kehle {
    fn neu(felder: &Felder, achse: usize, radius: f32, (kasten, zone, rand_mm): ((V, V), f32, f32), roh: &dyn Fn(V, f32) -> f32) -> Kehle {
        let r = felder.r;
        let (a, b) = ((achse + 1) % 3, (achse + 2) % 3);
        let rand = (radius / r.h).ceil() as usize + 2;
        let n = [r.n[a] + 2 * rand, r.n[b] + 2 * rand];
        let o = [r.o[a] - rand as f32 * r.h, r.o[b] - rand as f32 * r.h];
        // Umriss von der Seite gesehen: die Form ohne Rücksicht auf das Bauteil (`frei`) und das Bauteil
        let (mut frei, mut teil) = (vec![0.0f32; n[0] * n[1]], vec![0.0f32; n[0] * n[1]]);
        let mut fest = vec![false; n[0] * n[1]];
        for j in 0..n[1] {
            for i in 0..n[0] {
                let innen = |i: usize, n: usize| i.saturating_sub(rand).min(n - 1);
                let (mut w, mut t) = (f32::MAX, f32::MAX);
                let mut nah = false;
                for k in 0..r.n[achse] {
                    let mut c = [0; 3];
                    (c[a], c[b], c[achse]) = (innen(i, r.n[a]), innen(j, r.n[b]), k);
                    let z = c[0] + r.n[0] * (c[1] + r.n[1] * c[2]);
                    t = t.min(felder.tiefe[z]);
                    nah |= felder.haut[z] < rand_mm + r.h;
                    w = w.min(roh(r.ort(c[0], c[1], c[2]), felder.haut[z]));
                }
                let q = i + n[0] * j;
                (frei[q], teil[q], fest[q]) = (w, t, nah);
            }
        }
        for quer in 0..2 {
            let a = [a, b][quer];
            for oben in [false, true] {
                let kante = if oben { kasten.1[a] } else { kasten.0[a] };
                gerade_bis_zur_kante(&mut frei, &fest, n, quer, ((kante - o[quer]) / r.h, oben), zone / r.h);
            }
        }
        let umriss: Vec<f32> = frei.iter().zip(&teil).map(|(f, t)| f.max(*t).clamp(-r.h, r.h)).collect();
        // Aufblasen, dann um genauso viel wieder schrumpfen: enge Stellen bleiben dabei zu
        let weit = hoehenlinie_abstand(&umriss, n, 0.0, r.h, radius + 3.0 * r.h);
        let zurueck = hoehenlinie_abstand(&weit, n, radius, r.h, radius + 3.0 * r.h);
        // Dazu die unbeschnittene Form: gerade Kanten und Ecken kommen so allein vom Bauteil
        let f: Vec<f32> = zurueck.iter().zip(&frei).map(|(d, f)| (d + radius).min(*f)).collect();
        let innen = teil.iter().filter(|t| **t < 0.0).count().max(1);
        let anteil = f.iter().zip(&teil).filter(|(f, t)| **f < 0.0 && **t < 0.0).count() as f32 / innen as f32;
        Kehle { achse, o, h: r.h, n, f, anteil }
    }

    fn lesen(&self, p: V) -> f32 {
        let q = [p[(self.achse + 1) % 3], p[(self.achse + 2) % 3]];
        let mut i = [0usize; 2];
        let mut t = [0.0f32; 2];
        for k in 0..2 {
            let u = ((q[k] - self.o[k]) / self.h).clamp(0.0, (self.n[k] - 1) as f32 - 1e-3);
            i[k] = u as usize;
            t[k] = u - i[k] as f32;
        }
        let z = i[0] + self.n[0] * i[1];
        let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
        m(m(self.f[z], self.f[z + 1], t[0]), m(self.f[z + self.n[0]], self.f[z + self.n[0] + 1], t[0]), t[1])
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

/// Spannung in der Mitte des Würfels `i`: xx, yy, zz, xy, yz, zx. Verschiebungen sind mit E·h
/// skaliert, Dehnung = Verschiebung / h: für MPa noch durch h² teilen
pub fn zug(g: &Gitternetz, u: &U, i: usize) -> [f32; 6] {
    let v = ecken(g.r.n);
    let nu = 0.33f32;
    let (l, m) = (nu / ((1.0 + nu) * (1.0 - 2.0 * nu)), 0.5 / (1.0 + nu));
    let mut d = [[0.0f32; 3]; 3];
    for c in 0..8 {
        let w = u[g.knoten[i] as usize + v[c]];
        for a in 0..3 {
            let z = if c >> a & 1 == 1 { 0.25 } else { -0.25 };
            (0..3).for_each(|i| d[i][a] += w[i] * z);
        }
    }
    let spur = l * (d[0][0] + d[1][1] + d[2][2]);
    let q = |a: usize, b: usize| if a == b { spur + 2.0 * m * d[a][a] } else { m * (d[a][b] + d[b][a]) };
    [q(0, 0), q(1, 1), q(2, 2), q(0, 1), q(1, 2), q(0, 2)]
}

/// Vergleichsspannung (von Mises), skaliert wie bei `zug`
pub fn mises(g: &Gitternetz, u: &U, i: usize) -> f32 {
    let [x, y, z, xy, yz, xz] = zug(g, u, i);
    (0.5 * ((x - y).powi(2) + (y - z).powi(2) + (z - x).powi(2))
        + 3.0 * (xy.powi(2) + yz.powi(2) + xz.powi(2))).sqrt()
}

/// Was die Schichten auseinanderzieht oder gegeneinander verschiebt; Druck hält sie zusammen und
/// zählt nicht. Ohne Stapelrichtung der größte Zug in irgendeiner Richtung (Hauptspannung).
fn schicht(s: &[f32; 6], stapel: Option<usize>) -> f32 {
    let [x, y, z, xy, yz, xz] = *s;
    if let Some(a) = stapel {
        let (t, u) = [(xy, xz), (xy, yz), (yz, xz)][a];
        return (s[a].max(0.0).powi(2) + 3.0 * (t * t + u * u)).sqrt();
    }
    let m = (x + y + z) / 3.0;
    let (a, b, c) = (x - m, y - m, z - m);
    let p = ((a * a + b * b + c * c + 2.0 * (xy * xy + yz * yz + xz * xz)) / 6.0).sqrt();
    if p < 1e-20 {
        return m.max(0.0);
    }
    let det = a * (b * c - yz * yz) - xy * (xy * c - yz * xz) + xz * (xy * yz - b * xz);
    let winkel = (det / (2.0 * p * p * p)).clamp(-1.0, 1.0).acos() / 3.0;
    (m + 2.0 * p * winkel.cos()).max(0.0)
}

/// Vergleichsspannung (MPa) des ganzen Teils
pub fn spannung(g: &Gitternetz, u: &U, da: &[bool]) -> f32 { fast_hoechste(g, da, |i| mises(g, u, i)) }

/// Der Wert (MPa), unter dem 99,5 % des Materials liegen, denn einzelne Würfelecken rechnen immer
/// zu hoch.
fn fast_hoechste(g: &Gitternetz, da: &[bool], wert: impl Fn(usize) -> f32) -> f32 {
    let mut s: Vec<f32> = (0..da.len()).filter(|i| da[*i] && !g.nachbar.get(*i).is_some_and(|n| *n)).map(wert).collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_unstable_by(f32::total_cmp);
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
            halten: Vec::new(), rand: 2.0, anteil, dicke: 4.0, gleich: [false, true, false], durch: None, druck: None,
            elemente: 12_000, runden: 30, e_modul: 2000.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: false,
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
            rand: 3.5, anteil: schalter("GW_ANTEIL", 0.22), dicke: schalter("GW_DICKE", 7.0), gleich: [true, true, false], durch: None, druck: None, elemente, runden: 30, e_modul: 70_000.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: false,
        };
        let t = std::time::Instant::now();
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?}: {:.1} %, {} Dreiecke, cg {}, lose {}, voll {:.4} mm, Form {:?}", t.elapsed(), 100.0 * f.netz.volumen() / teil.volumen(), f.netz.d.len(), f.cg, f.lose, f.voll, f.werte);
        bunt(&f);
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
            halten: Vec::new(), rand: schalter("GW_RAND", 4.0), anteil: schalter("GW_ANTEIL", 0.3), dicke: schalter("GW_DICKE", 6.0), gleich: [false; 3], durch: None, druck: None,
            elemente: schalter("GW_N", 50_000.0) as usize, runden: schalter("GW_RUNDEN", 42.0) as usize, e_modul: 2800.0, leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: false,
        };
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        let frei = |p: V| bohrung(p) > 17.5 && p[0] < 74.0 && p[1] > 0.5 && p[1] < 49.5 && p[2] > 0.5 && p[2] < 79.5;
        println!("Wellen {:.2} Grad, {:.1} %, lose {}, dicht {}, {} Dreiecke, {:?}", wellen(&f.netz, frei), 100.0 * f.netz.volumen() / teil.volumen(), f.lose, f.netz.geschlossen(), f.netz.d.len(), f.werte);
        stl(&f.netz);
    }

    /// GW_BUNT=ordner: die Form in Belastungsfarben
    fn bunt(f: &Form) {
        if let Ok(z) = std::env::var("GW_BUNT") {
            let (kopf, d, rot) = crate::farbe::dateien(&f.belastung, &f.netz, "farbe");
            println!("rot ab {rot}, {} Dateien, Spitze an der Oberfläche {}", d.len(), f.netz.p.iter().map(|p| f.belastung.an(*p)).fold(0.0, f32::max));
            d.iter().enumerate().for_each(|(i, d)| std::fs::write(format!("{z}/farbe-{}.bin", i + 1), d).unwrap());
            std::fs::write(format!("{z}/farbe.gltf"), kopf.to_string()).unwrap();
        }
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

    /// Deckt sich die Fläche oben und unten und passt das Volumen dazu, ist das Teil überall gleich dick
    #[test]
    fn durchgehend_gleich_dick() {
        let (teil, mut a) = arm(0.4);
        a.dicke = schalter("GW_DICKE", a.dicke);
        a.anteil = schalter("GW_ANTEIL", a.anteil);
        a.runden = schalter("GW_RUNDEN", a.runden as f32) as usize;
        a.elemente = schalter("GW_N", a.elemente as f32) as usize;
        a.durch = Some(1);
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        let deckel = |y: f32| f.netz.inhalt(&seite(&f.netz, |p| (p[1] - y).abs() < 0.01));
        let (u, o, v) = (deckel(0.0), deckel(20.0), f.netz.volumen());
        println!("{u} {o} {} {:?} gerissen {}", v / 20.0, f.werte, f.gerissen);
        stl(&f.netz);
        assert!(f.netz.geschlossen() && f.lose == 0);
        assert!((u / o - 1.0).abs() < 0.01 && (v / (20.0 * u) - 1.0).abs() < 0.01);
        assert!((v / teil.volumen() - 0.4).abs() < 0.03 && !f.gerissen);
    }

    /// Voller Kragbalken: die Farben müssen der Balkentheorie folgen
    #[test]
    fn belastung_folgt_der_balkentheorie() {
        let (teil, a) = arm(1.0);
        let (g, fest, lasten) = a.zerlegen(&teil).unwrap();
        let da = vec![true; g.aktiv.len()];
        let mut u: Vec<U> = lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
        a.nachrechnen(&g, &mut Loeser::neu(g.r.n, &g.knoten, fest), &lasten, &mut u, &da, &mut 0);
        let b = Belastung::neu(&g, &u, &da);
        for x in [30.0, 50.0, 70.0] {
            // Biegung außen M/W mit W = 20*40²/6, in der Mitte nur Schub: 1,5 F/A * √3
            let soll = 100.0 * (100.0 - x) / (20.0 * 1600.0 / 6.0);
            let (oben, unten, mitte) = (b.an([x, 10.0, 40.0]), b.an([x, 10.0, 0.0]), b.an([x, 10.0, 20.0]));
            println!("{x}: soll {soll} oben {oben} unten {unten} mitte {mitte}");
            assert!((oben / soll - 1.0).abs() < 0.15 && (unten / soll - 1.0).abs() < 0.15);
            assert!((mitte / 0.325 - 1.0).abs() < 0.2);
        }
    }

    /// Säule 6x6x100, unten fest, oben gedrückt: knickt bei π² E I / (4 L²) (Euler)
    #[test]
    fn saeule_knickt_nach_euler() {
        let teil = quader([0.0; 3], [6.0, 6.0, 100.0]);
        let (_, vorlage) = arm(1.0);
        let mit = |kraft: V| {
            let a = Formauftrag { fest: seite(&teil, |p| p[2] < 0.01), lasten: vec![Last { flaechen: seite(&teil, |p| p[2] > 99.9), kraft }], rand: 0.5, elemente: schalter("GW_N", 8_534.0) as usize, ..vorlage_neu(&vorlage) };
            let (g, fest, lasten) = a.zerlegen(&teil).unwrap();
            let da = vec![true; g.aktiv.len()];
            let mut u: Vec<U> = lasten.iter().map(|f| vec![[0.0; 3]; f.len()]).collect();
            let mut l = Loeser::neu(g.r.n, &g.knoten, fest);
            a.nachrechnen(&g, &mut l, &lasten, &mut u, &da, &mut 0);
            (a.zusatz(&g, &l, &u, &da, Some(2))[0], a.zusatz(&g, &l, &u, &da, None)[0])
        };
        let soll = std::f32::consts::PI.powi(2) * 2000.0 * 6f32.powi(4) / 12.0 / (4.0 * 1e4) / 20.0;
        let (druck, _) = mit([0.0, 0.0, -20.0]);
        let (zug, frei) = mit([0.0, 0.0, 20.0]);
        println!("knickt bei {} statt {soll}, Schichten {druck:?} {zug:?} {frei:?}", druck.1);
        assert!((druck.1 / soll - 1.0).abs() < 0.06);
        // Beim Ziehen knickt nichts, dafür zieht es die Schichten auseinander: F/A = 0,56 MPa
        assert!(zug.1 > 50.0 * soll);
        assert!((zug.0 / 0.5556 - 1.0).abs() < 0.12 && (frei.0 / 0.5556 - 1.0).abs() < 0.12 && druck.0 < 0.3);
    }

    fn vorlage_neu(a: &Formauftrag) -> Formauftrag {
        Formauftrag { fest: Vec::new(), lasten: Vec::new(), halten: Vec::new(), ..*a }
    }

    #[test]
    fn hauptspannung_stimmt() {
        // Zug 3 schräg in Richtung (1,1,0)/√2 plus 1 in z
        let s = [1.5, 1.5, 1.0, 1.5, 0.0, 0.0];
        assert!((schicht(&s, None) - 3.0).abs() < 1e-4);
        assert!((schicht(&s, Some(2)) - 1.0).abs() < 1e-5);
        assert_eq!(schicht(&[-2.0, -2.0, -2.0, 0.0, 0.0, 0.0], None), 0.0);
    }

    /// Mit Druckrichtung bleibt vom Überhang nur ein kleiner Rest, und die Form trägt fast genauso gut
    #[test]
    fn druckrichtung_vermeidet_ueberhang() {
        let (teil, mut a) = arm(0.4);
        let ohne = a.bauen(&teil, |_, _| ()).unwrap();
        a.druck = Some((2, false));
        let mit = a.bauen(&teil, |_, _| ()).unwrap();
        let (vorher, nachher) = (ueberhang(&ohne.netz, 50.0), ueberhang(&mit.netz, 50.0));
        stl(&mit.netz);
        println!("Überhang {vorher:.0} -> {nachher:.0} mm², {:?} -> {:?}", ohne.werte, mit.werte);
        assert!(mit.netz.geschlossen() && mit.lose == 0);
        assert!(nachher < 0.35 * vorher, "{vorher} {nachher}");
        assert!(mit.werte[0].0 < 1.3 * ohne.werte[0].0);
    }

    /// Fläche (mm²), die mehr als `grad` überhängt und Stützen bräuchte; ohne das, was auf der Platte liegt
    fn ueberhang(n: &Netz, grad: f32) -> f32 {
        let boden = n.kasten().0[2];
        (0..n.d.len()).filter(|i| n.normale(*i)[2] < -grad.to_radians().sin() && n.mitte(*i)[2] > boden + 0.3).map(|i| n.inhalt(&[i]) as f32).sum()
    }

    /// Wandkonsole 100x30x60, links fest, Kraft vorn: GW_DRUCK=1 druckt sie auf der Unterseite
    #[test]
    #[ignore]
    fn drucken() {
        let teil = quader([0.0; 3], [100.0, 30.0, 60.0]);
        let a = Formauftrag {
            fest: seite(&teil, |p| p[0] < 0.01), lasten: vec![Last { flaechen: seite(&teil, |p| p[0] > 99.9), kraft: [0.0, 0.0, -300.0] }],
            halten: Vec::new(), rand: 3.0, anteil: schalter("GW_ANTEIL", 0.3), dicke: schalter("GW_DICKE", 6.0), gleich: [false, true, false],
            durch: None, druck: (schalter("GW_DRUCK", 1.0) > 0.0).then_some((2, false)), elemente: schalter("GW_N", 50_000.0) as usize, runden: schalter("GW_RUNDEN", 42.0) as usize, e_modul: 2800.0,
            leer: (LEER, LEER), zuviel: 0.0, filter: schalter("GW_FILTER", 0.7), exponent: (1.5, 3.0), schritte: 60, scharf: schalter("GW_SCHARF", 8.0), rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: false,
        };
        let t = std::time::Instant::now();
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?}: {:.1} %, lose {}, dicht {}, {:?}, Überhang >45: {:.0} mm², >55: {:.0} mm², >65: {:.0}", t.elapsed(), 100.0 * f.netz.volumen() / teil.volumen(), f.lose, f.netz.geschlossen(), f.werte,
            ueberhang(&f.netz, 45.0), ueberhang(&f.netz, 55.0), ueberhang(&f.netz, 65.0));
        bunt(&f);
        stl(&f.netz);
    }

    fn verschweissen(ecken: Vec<[V; 3]>) -> Netz {
        let mut nummer = std::collections::HashMap::new();
        let mut netz = Netz { p: Vec::new(), d: Vec::new() };
        for t in ecken {
            let d = t.map(|p| *nummer.entry(p.map(|x| (x * 1000.0).round() as i32)).or_insert_with(|| { netz.p.push(p); netz.p.len() as u32 - 1 }));
            if d[0] != d[1] && d[1] != d[2] && d[2] != d[0] { netz.d.push(d) }
        }
        netz
    }

    /// Block mit vier Füßen unten in den Ecken, Kraft oben über der einen Hälfte: die anderen Füße tragen fast nichts
    #[test]
    fn jeder_fuss_haengt_dran() {
        let gross = [50.0f32, 70.0, 40.0];
        let mut ecken = Vec::new();
        for a in 0..3 {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            for oben in [false, true] {
                for (i, j) in (0..(gross[b] / 5.0) as usize).flat_map(|i| (0..(gross[c] / 5.0) as usize).map(move |j| (i, j))) {
                    let p = |x: usize, y: usize| { let mut p = [0.0; 3]; p[a] = if oben { gross[a] } else { 0.0 }; p[b] = (i + x) as f32 * 5.0; p[c] = (j + y) as f32 * 5.0; p };
                    let q = if oben { [p(0, 0), p(1, 0), p(1, 1), p(0, 1)] } else { [p(0, 0), p(0, 1), p(1, 1), p(1, 0)] };
                    ecken.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                }
            }
        }
        let teil = verschweissen(ecken);
        assert!(teil.geschlossen() && (teil.volumen() - 140_000.0).abs() < 1.0);
        let rand = |x: f32, g: f32| x < 10.0 || x > g - 10.0;
        let a = Formauftrag {
            fest: seite(&teil, |p| p[2] < 0.01 && rand(p[0], 50.0) && rand(p[1], 70.0)),
            lasten: vec![Last { flaechen: seite(&teil, |p| p[2] > 39.9 && (p[0] - 25.0).abs() < 5.0 && p[1] < 30.0), kraft: [100.0, 100.0, -400.0] }],
            anteil: schalter("GW_ANTEIL", 0.12), dicke: 6.0, elemente: schalter("GW_N", 18_000.0) as usize, runden: 30, druck: None, e_modul: 2800.0, ..laschenauftrag(&lasche())
        };
        for gleich in [[false; 3], [true, true, false]] {
            let a = Formauftrag { fest: a.fest.clone(), lasten: vec![Last { flaechen: a.lasten[0].flaechen.clone(), kraft: a.lasten[0].kraft }], halten: Vec::new(), gleich, sucht: true, ..a };
            let ohne = Formauftrag { fest: a.fest.clone(), lasten: vec![Last { flaechen: a.lasten[0].flaechen.clone(), kraft: a.lasten[0].kraft }], halten: Vec::new(), verbraucht: || 1.0, ..a }.bauen(&teil, |_, _| ()).unwrap();
            let f = a.bauen(&teil, |_, _| ()).unwrap();
            stl(&f.netz);
            println!("Füße {gleich:?}: erster Anlauf gerissen {}, {:?}, jetzt {} {:?} lose {}", ohne.gerissen, ohne.werte, f.gerissen, f.werte, f.lose);
            assert!(!f.gerissen && f.lose == 0 && f.netz.geschlossen() && (gleich[0] || ohne.gerissen));
            for (x, y) in [(5.0, 5.0), (45.0, 5.0), (5.0, 65.0), (45.0, 65.0)] {
                assert!(f.netz.p.iter().any(|p| p[2] < 0.1 && (p[0] - x).abs() < 6.0 && (p[1] - y).abs() < 6.0), "Fuß {x} {y} fehlt");
            }
        }
    }

    /// Lasche: zwei Bohrungen, die Kraft drückt von oben auf die untere zu
    fn lasche() -> Netz {
        let (r, aussen, halb, dick) = (4.0f32, 9.0f32, 24.0f32, 10.0f32);
        let ecke = (-halb).atan2(aussen);
        let mut w: Vec<f32> = (0..64).map(|i| i as f32 / 64.0 * std::f32::consts::TAU - std::f32::consts::PI).collect();
        w.extend([ecke, -std::f32::consts::PI - ecke]);
        w.sort_by(f32::total_cmp);
        // Obere Hälfte um die obere Bohrung (z von 0 bis oben), die untere gespiegelt
        let rand = |w: f32| -> [f32; 2] {
            let (s, c) = w.sin_cos();
            if s >= 0.0 { return [aussen * c, halb + aussen * s] }
            let t = (halb / -s).min(aussen / c.abs().max(1e-9));
            [t * c, halb + t * s]
        };
        let mut ecken: Vec<[V; 3]> = Vec::new();
        for seite in [1.0f32, -1.0] {
            for i in 0..w.len() {
                let (a, b) = (w[i], w[(i + 1) % w.len()]);
                let innen = |w: f32| [r * w.cos(), halb + r * w.sin()];
                let mut vier = |p: [V; 4], um: bool| for t in [[0, 1, 2], [0, 2, 3]] {
                    let t = if um { [t[0], t[2], t[1]] } else { t };
                    ecken.push(t.map(|k| p[k]));
                };
                let v = |p: [f32; 2], y: f32| [p[0], y, seite * p[1]];
                let um = seite < 0.0;
                vier([v(innen(a), 0.0), v(rand(a), 0.0), v(rand(b), 0.0), v(innen(b), 0.0)], um);
                vier([v(innen(a), dick), v(rand(a), dick), v(rand(b), dick), v(innen(b), dick)], !um);
                vier([v(innen(a), 0.0), v(innen(b), 0.0), v(innen(b), dick), v(innen(a), dick)], um);
                // Die Mitte ist innen, keine Wand
                if rand(a)[1] > 1e-3 || rand(b)[1] > 1e-3 {
                    vier([v(rand(a), 0.0), v(rand(a), dick), v(rand(b), dick), v(rand(b), 0.0)], um);
                }
            }
        }
        verschweissen(ecken)
    }

    fn laschenauftrag(teil: &Netz) -> Formauftrag {
        let loch = |z: f32| seite(teil, |p| (p[0].hypot(p[2] - z) - 4.0).abs() < 0.05 && p[1] > 0.1 && p[1] < 9.9);
        Formauftrag {
            fest: loch(-24.0), lasten: vec![Last { flaechen: loch(24.0), kraft: [schalter("GW_QUER", 0.0), schalter("GW_QUER", 0.0), -500.0] }],
            halten: Vec::new(), rand: 4.0, anteil: schalter("GW_ANTEIL", 0.5), dicke: schalter("GW_DICKE", 6.0), gleich: [schalter("GW_GLEICH", 0.0) > 0.0, schalter("GW_GLEICH", 0.0) > 0.0, schalter("GW_GLEICH", 0.0) > 1.0],
            durch: None, druck: (schalter("GW_DRUCK", 1.0) > 0.0).then_some((2, false)), elemente: schalter("GW_N", 18_000.0) as usize, runden: schalter("GW_RUNDEN", 30.0) as usize, e_modul: 210_000.0,
            leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: schalter("GW_RUND", 0.0) > 0.0,
        }
    }

    /// Mit Druckrichtung fehlte hier das Stück unter dem oberen Ring, und die Reserve sah trotzdem gut aus
    #[test]
    fn lasche_bleibt_ganz() {
        let teil = lasche();
        let a = Formauftrag { anteil: 0.45, elemente: 18_000, runden: 30, ..laschenauftrag(&teil) };
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?} lose {}", f.werte, f.lose);
        assert!(!f.gerissen && f.lose == 0 && f.netz.geschlossen() && f.werte[0].0 < 0.004);
    }

    /// Schräg gezogen: ohne `rund` endete eine Wand knapp vor dem Ring, sie hing nur an einer schmalen Stelle
    #[test]
    fn rund_ist_fester() {
        let teil = lasche();
        let bauen = |rund: bool, druck: Option<(usize, bool)>| {
            let a = laschenauftrag(&teil);
            let last = vec![Last { flaechen: a.lasten[0].flaechen.clone(), kraft: [500.0; 3] }];
            Formauftrag { anteil: 0.5, elemente: 18_000, runden: 30, gleich: [false; 3], druck, lasten: last, rund, ..a }.bauen(&teil, |_, _| ()).unwrap()
        };
        let (alt, neu, stehend) = (bauen(false, None), bauen(true, None), bauen(true, Some((2, false))));
        println!("alt {:?}, rund {:?}, mit Druckrichtung {:?}", alt.werte, neu.werte, stehend.werte);
        for f in [&neu, &stehend] {
            assert!(!f.gerissen && f.lose == 0 && f.netz.geschlossen());
            let v = f.netz.volumen() / teil.volumen();
            assert!((0.44..0.53).contains(&v), "{v}");
            // Bohrungen bleiben genau
            assert!(f.netz.p.iter().all(|p| p[0].hypot(p[2].abs() - 24.0) > 3.95));
        }
        assert!(neu.werte[0].1 < alt.werte[0].1);
    }

    /// Mit Querkraft und Symmetrie endeten die Beine kurz vor dem Ring
    #[test]
    fn symmetrie_bleibt_ganz() {
        let teil = lasche();
        let last = || vec![Last { kraft: [10.0, 10.0, -10.0], ..laschenauftrag(&teil).lasten.remove(0) }];
        let a = Formauftrag { anteil: 0.45, elemente: 12_000, runden: 30, druck: None, lasten: last(), gleich: [true, true, false], ..laschenauftrag(&teil) };
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?} lose {}", f.werte, f.lose);
        assert!(!f.gerissen && f.lose == 0 && f.netz.geschlossen());
        // Ohne Zeit für einen zweiten Anlauf wird der Riss wenigstens gemeldet
        let ohne_zeit = Formauftrag { verbraucht: || 1.0, lasten: last(), fest: a.fest.clone(), halten: Vec::new(), ..a };
        assert!(ohne_zeit.bauen(&teil, |_, _| ()).unwrap().gerissen);
        // In der Suche nach der leichtesten Form hilft stattdessen mehr Material
        assert!(Formauftrag { sucht: true, ..a }.bauen(&teil, |_, _| ()).unwrap().gerissen);
    }

    /// Außenflächen als Auswahl: egal wie die Würfel in die Länge passen, das volle Teil hält
    #[test]
    fn kein_fehlalarm_an_aussenflaechen() {
        for elemente in [5000, 5700, 6500, 7400, 8400, 9600, 11_000] {
            let teil = quader([0.0; 3], [100.0, 30.0, 60.0]);
            let a = Formauftrag {
                fest: seite(&teil, |p| p[0] < 0.01), lasten: vec![Last { flaechen: seite(&teil, |p| p[0] > 99.9), kraft: [0.0, 0.0, -300.0] }],
                halten: seite(&teil, |p| p[2] < 0.01), elemente, ..laschenauftrag(&lasche())
            };
            let (g, fest, lasten) = a.zerlegen(&teil).unwrap();
            assert!(zusammen(&g, &vec![true; g.aktiv.len()], &fest, &lasten));
            let gruppen = a.gruppen(&teil, &g);
            assert_eq!(gruppen.len(), 2);
            // Nur Eckpunkte wären zu leicht: Punkte mitten auf den Flächen dazu
            let mut netz = Netz { p: teil.p.clone(), d: teil.d.clone() };
            netz.p.retain(|p| p[0] > 1.0 && p[0] < 99.0);
            netz.p.extend([[0.0, 15.0, 30.0], [100.0, 15.0, 30.0], [50.0, 15.0, 0.0]]);
            assert_eq!(a.netz_haelt(&teil, &g, &netz, 0, &gruppen), (true, vec![]), "{elemente}");
        }
    }

    #[test]
    fn luecken_werden_erkannt() {
        let teil = lasche();
        let a = Formauftrag { elemente: 6000, ..laschenauftrag(&teil) };
        let (g, fest, lasten) = a.zerlegen(&teil).unwrap();
        let z = |i: usize| g.r.o[2] + (g.aktiv[i] as usize / (g.r.n[0] * g.r.n[1])) as f32 * g.r.h;
        assert!(zusammen(&g, &vec![true; g.aktiv.len()], &fest, &lasten));
        // Eine fehlende Schicht Würfel reicht
        let da: Vec<bool> = (0..g.aktiv.len()).map(|i| (z(i) - 5.0).abs() > 0.51 * g.r.h).collect();
        assert!(!zusammen(&g, &da, &fest, &lasten));
        // Dasselbe an der Oberfläche: ganz, und nur zwei getrennte Enden
        assert!(a.netz_haelt(&teil, &g, &teil, 0, &[]).0 && a.netz_haelt(&teil, &g, &teil, 1, &[]).0);
        let mut enden = Netz { p: teil.p.clone(), d: (0..teil.d.len()).filter(|i| { let e = teil.ecken(*i); e.iter().all(|p| p[2] > 0.1) || e.iter().all(|p| p[2] < -0.1) }).map(|i| teil.d[i]).collect() };
        assert!(!a.netz_haelt(&teil, &g, &enden, 1, &[]).0);
        enden.p.iter_mut().for_each(|p| p[2] = p[2].min(0.0));
        assert!(!a.netz_haelt(&teil, &g, &enden, 0, &[]).0);
    }

    #[test]
    #[ignore]
    fn laschenkurve() {
        let teil = lasche();
        assert!(teil.geschlossen() && teil.volumen() > 0.0, "{} {}", teil.geschlossen(), teil.volumen());
        let a = laschenauftrag(&teil);
        match a.bauen(&teil, |_, _| ()) {
            Ok(f) => {
                stl(&f.netz);
                println!("KURVE N {} Anteil {:.2}: Volumen {:.1} %, Werkstoff {:.2}, Knicken {:.2}, gibt {:.4} mm, lose {} gerissen {}", a.elemente, a.anteil, 100.0 * f.netz.volumen() / teil.volumen(), 235.0 / f.werte[0].1, f.zusatz[0].1, f.werte[0].0, f.lose, f.gerissen)
            }
            Err(e) => println!("KURVE N {} Anteil {:.2}: {e}", a.elemente, a.anteil),
        }
    }

    /// Reserve über der Materialmenge, wie sie „So leicht wie möglich“ sieht: GW_ANTEIL, GW_DRUCK, GW_N
    #[test]
    #[ignore]
    fn reservekurve() {
        let teil = quader([0.0; 3], [100.0, 30.0, 60.0]);
        let a = Formauftrag {
            fest: seite(&teil, |p| p[0] < 0.01), lasten: vec![Last { flaechen: seite(&teil, |p| p[0] > 99.9), kraft: [0.0, 0.0, -100.0] }],
            halten: Vec::new(), rand: 4.0, anteil: schalter("GW_ANTEIL", 0.15), dicke: schalter("GW_DICKE", 5.0), gleich: [false, true, false],
            durch: None, druck: (schalter("GW_DRUCK", 1.0) > 0.0).then_some((2, false)), elemente: schalter("GW_N", 18_000.0) as usize, runden: schalter("GW_RUNDEN", 30.0) as usize, e_modul: 2800.0,
            leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: schalter("GW_RUND", 0.0) > 0.0,
        };
        match a.bauen(&teil, |_, _| ()) {
            Ok(f) => { stl(&f.netz); println!("KURVE N {} Anteil {:.3}: Volumen {:.1} %, Werkstoff {:.2}, Schichten {:.2}, Knicken {:.2}, gibt {:.3} mm, lose {}", a.elemente, a.anteil, 100.0 * f.netz.volumen() / teil.volumen(), 40.0 / f.werte[0].1, 20.0 / f.zusatz[0].0, f.zusatz[0].1, f.werte[0].0, f.lose) }
            Err(e) => println!("KURVE N {} Anteil {:.3}: {e}", a.elemente, a.anteil),
        }
    }

    /// GW_PLATTE=platte.json: die Platte des Users (10x220x60), zwei Füße unten fest, Kraft oben Mitte
    #[test]
    #[ignore]
    fn platte() {
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("GW_PLATTE").unwrap()).unwrap()).unwrap();
        let teil = Netz { p: serde_json::from_value(j["positions"].clone()).unwrap(), d: serde_json::from_value(j["triangles"].clone()).unwrap() };
        let fleck = |z: f32, a: f32, b: f32| (0..teil.d.len()).filter(|i| teil.ecken(*i).iter().all(|p| (p[2] - z).abs() < 0.01 && p[1] > a - 0.01 && p[1] < b + 0.01)).collect::<Vec<_>>();
        let mut fest = fleck(0.0, -220.0, -200.0);
        fest.extend(fleck(0.0, -20.0, 0.0));
        let a = Formauftrag {
            fest, lasten: vec![Last { flaechen: fleck(60.0, -120.0, -100.0), kraft: [0.0, 0.0, -500.0] }],
            halten: Vec::new(), rand: 4.0, anteil: schalter("GW_ANTEIL", 0.3), dicke: schalter("GW_DICKE", 6.0), gleich: [false, true, false],
            durch: (schalter("GW_DURCH", 1.0) > 0.0).then_some(0), druck: (schalter("GW_DRUCK", 0.0) > 0.0).then_some((2, false)), elemente: schalter("GW_N", 50_000.0) as usize, runden: 42, e_modul: 2800.0,
            leer: (LEER, LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3), verbraucht: || 0.0, sucht: false, rund: false,
        };
        let t = std::time::Instant::now();
        let f = a.bauen(&teil, |_, _| ()).unwrap();
        println!("{:?}: {:.1} %, lose {}, dicht {}, {} Dreiecke, Würfel {:.2}, {:?}", t.elapsed(), 100.0 * f.netz.volumen() / teil.volumen(), f.lose, f.netz.geschlossen(), f.netz.d.len(), f.schritt, f.werte);
        bunt(&f);
        stl(&f.netz);
    }

    #[test]
    fn zu_viel_rand_gibt_klare_meldung() {
        let (teil, mut a) = arm(0.1);
        a.rand = 10.0;
        assert!(a.bauen(&teil, |_, _| ()).is_err());
    }
}
