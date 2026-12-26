//! Druckrichtung: was ein 3D-Drucker ohne Stützen ablegen kann.
//!
//! Nach der veröffentlichten Idee von Langelaar (2016/2017): Schicht für Schicht darf ein Würfel
//! höchstens so dicht sein wie der dichteste der fünf Würfel unter ihm (darunter und dessen vier
//! Nachbarn). Wände neigen sich so höchstens 45 Grad, und nichts schwebt. „Höchstens“ und „der
//! dichteste“ sind weich gerechnet, damit die Formsuche die Ableitungen dazu bekommt.

use crate::form::Gitternetz;

/// Schärfe des weichen „der dichteste“ und des weichen „höchstens“
const P: i32 = 40;
const Q: f32 = 40.0 - 2.321_928;
const EPS: f32 = 1e-4;
const NIE: u32 = u32::MAX;

pub struct Druck {
    /// Würfel von der Druckplatte an aufwärts
    reihe: Vec<u32>,
    /// Die fünf Würfel darunter; der erste ist `NIE`, wenn der Würfel auf der wenn der Würfel auf der Platte, im festen Rand oder über einer
    /// Öffnung des Bauteils liegt (die hat der User so gezeichnet)
    unter: Vec<[u32; 5]>,
}

impl Druck {
    /// `oben`: die Platte liegt am hohen Ende der Achse
    pub fn neu(g: &Gitternetz, achse: usize, oben: bool) -> Druck {
        let n = g.r.n;
        let ort = |i: u32| { let i = i as usize; [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])] };
        let mut nummer = vec![NIE; g.r.anzahl()];
        g.aktiv.iter().enumerate().for_each(|(k, i)| nummer[*i as usize] = k as u32);
        let hoehe = |i: u32| { let z = ort(i)[achse]; if oben { n[achse] - 1 - z } else { z } };
        let mut reihe: Vec<u32> = (0..g.aktiv.len() as u32).collect();
        reihe.sort_by_key(|k| hoehe(g.aktiv[*k as usize]));
        let unter = g.aktiv.iter().zip(&g.stehen).map(|(i, steht)| {
            let mut c = ort(*i);
            // Der Rand um die gewählten Flächen bleibt immer ganz stehen. Rechnete er über Luft nur mit
            // halber Dichte, lohnte sich die Verbindung zu ihm nicht, und genau dort risse das Teil
            if hoehe(*i) == 0 || *steht {
                return [NIE; 5];
            }
            c[achse] = if oben { c[achse] + 1 } else { c[achse] - 1 };
            let mut u = [NIE; 5];
            for (k, u) in u.iter_mut().enumerate() {
                let mut d = c;
                if k > 0 {
                    let a = (achse + 1 + (k - 1) / 2) % 3;
                    match k % 2 {
                        0 if d[a] + 1 < n[a] => d[a] += 1,
                        1 if d[a] > 0 => d[a] -= 1,
                        _ => continue,
                    }
                }
                *u = nummer[d[0] + n[0] * (d[1] + n[1] * d[2])];
            }
            u
        }).collect();
        Druck { reihe, unter }
    }

    fn stuetze(u: &[u32; 5], t: &[f32]) -> f32 {
        u.iter().filter(|u| **u != NIE).map(|u| t[*u as usize].powi(P)).sum::<f32>()
    }

    /// Aus der gewünschten Dichte wird die druckbare.
    pub fn vor(&self, x: &mut [f32]) {
        for k in &self.reihe {
            let (k, u) = (*k as usize, &self.unter[*k as usize]);
            if u[0] != NIE {
                let s = Self::stuetze(u, x).powf(1.0 / Q);
                x[k] = (0.5 * (x[k] + s - ((x[k] - s).powi(2) + EPS).sqrt() + EPS.sqrt())).max(0.0);
            }
        }
    }

    /// Ableitungen nach der druckbaren Dichte `t` werden zu Ableitungen nach der gewünschten `x`.
    pub fn zurueck(&self, x: &[f32], t: &[f32], d: &mut [f32]) {
        for k in self.reihe.iter().rev() {
            let (k, u) = (*k as usize, &self.unter[*k as usize]);
            if u[0] == NIE {
                continue;
            }
            let summe = Self::stuetze(u, t);
            let s = summe.powf(1.0 / Q);
            let w = (x[k] - s) / ((x[k] - s).powi(2) + EPS).sqrt();
            let ds = 0.5 * (1.0 + w) * d[k];
            d[k] *= 0.5 * (1.0 - w);
            if summe > 1e-30 {
                let f = ds * P as f32 / Q * s / summe;
                u.iter().filter(|u| **u != NIE).for_each(|u| d[*u as usize] += f * t[*u as usize].powi(P - 1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kern::Raster;

    fn wuerfel(n: [usize; 3]) -> Gitternetz {
        let z = n[0] * n[1] * n[2];
        Gitternetz { r: Raster { o: [0.0; 3], h: 1.0, n }, aktiv: (0..z as u32).collect(), knoten: Vec::new(), stehen: vec![false; z], nachbar: Vec::new() }
    }

    #[test]
    fn schwebendes_faellt_weg_und_schraegen_bleiben() {
        let g = wuerfel([9, 1, 6]);
        for oben in [false, true] {
            let d = Druck::neu(&g, 2, oben);
            let mut x = vec![0.0; 54];
            let ort = |i: usize, k: usize| i + 9 * if oben { 5 - k } else { k };
            // Schräge mit 45 Grad und ein schwebender Balken
            (0..6).for_each(|k| x[ort(k, k)] = 1.0);
            x[ort(8, 3)] = 1.0;
            d.vor(&mut x);
            (0..6).for_each(|k| assert!(x[ort(k, k)] > 0.95, "{k} {}", x[ort(k, k)]));
            assert!(x[ort(8, 3)] < 0.05, "{}", x[ort(8, 3)]);
        }
    }

    #[test]
    fn ableitung_stimmt() {
        let g = wuerfel([4, 3, 4]);
        let d = Druck::neu(&g, 2, false);
        let x: Vec<f32> = (0..48).map(|i| 0.35 + 0.6 * ((i * 37 % 48) as f32 / 48.0)).collect();
        let gewicht: Vec<f32> = (0..48).map(|i| 1.0 + (i * 13 % 7) as f32).collect();
        let wert = |x: &[f32]| { let mut t = x.to_vec(); d.vor(&mut t); t.iter().zip(&gewicht).map(|(t, g)| f64::from(t * g)).sum::<f64>() };
        let mut t = x.clone();
        d.vor(&mut t);
        let mut ab = gewicht.clone();
        d.zurueck(&x, &t, &mut ab);
        for i in 0..48 {
            let (mut a, mut b) = (x.clone(), x.clone());
            a[i] += 2e-3;
            b[i] -= 2e-3;
            let soll = (wert(&a) - wert(&b)) / 4e-3;
            assert!((soll - f64::from(ab[i])).abs() < 0.08 * soll.abs().max(1.0), "{i}: {soll} {}", ab[i]);
        }
    }
}
