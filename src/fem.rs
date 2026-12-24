//! Lineare Elastizität auf einem Würfelraster: 8-Knoten-Elemente, gelöst mit dem
//! Verfahren der konjugierten Gradienten und einem Mehrgitter als Vorkonditionierer.
//! Auf der feinsten Stufe teilen sich alle Elemente dieselbe Steifigkeit. Die gröberen Stufen
//! bekommen ihre Matrizen aus den feineren (Galerkin), sonst stockt es bei löchrigem Material.

/// Steifigkeit eines Würfels mit Kantenlänge 1 und E = 1. Ecke = Bits x, y, z.
pub fn steifigkeit(nu: f64) -> [[f32; 24]; 24] {
    let mut k = [[0.0f64; 24]; 24];
    let (l, m) = (nu / ((1.0 + nu) * (1.0 - 2.0 * nu)), 0.5 / (1.0 + nu));
    let g = 0.5 / 3.0f64.sqrt();
    for q in 0..8 {
        let p = [0, 1, 2].map(|a| if q >> a & 1 == 1 { 0.5 + g } else { 0.5 - g });
        let d: [[f64; 3]; 8] = std::array::from_fn(|c| {
            let f = |a: usize| if c >> a & 1 == 1 { p[a] } else { 1.0 - p[a] };
            let s = |a: usize| if c >> a & 1 == 1 { 1.0 } else { -1.0 };
            [s(0) * f(1) * f(2), f(0) * s(1) * f(2), f(0) * f(1) * s(2)]
        });
        for a in 0..8 {
            for b in 0..8 {
                let s: f64 = (0..3).map(|i| d[a][i] * d[b][i]).sum();
                for i in 0..3 {
                    for j in 0..3 {
                        let mut w = l * d[a][i] * d[b][j] + m * d[a][j] * d[b][i];
                        if i == j {
                            w += m * s;
                        }
                        k[3 * a + i][3 * b + j] += w / 8.0;
                    }
                }
            }
        }
    }
    k.map(|z| z.map(|x| x as f32))
}

/// Eine Rasterstufe. `n` = Elemente je Richtung, Knoten sind je eins mehr.
struct Stufe {
    n: [usize; 3],
    /// Aktive Elemente: (erster Knoten, Steifigkeit samt Kantenlänge; die nur auf der feinsten Stufe)
    el: Vec<(u32, f32)>,
    /// Gröbere Stufen: eigene Matrix je Element
    k: Vec<Matrix>,
    /// Nummer des Elements darüber und welches seiner acht Kinder es ist
    oben: Vec<(u32, u8)>,
    /// Kehrwert der Diagonale je Knoten und Richtung; 0 = fest oder unbenutzt
    dia: Vec<[f32; 3]>,
    fest: Vec<bool>,
}

pub type U = Vec<[f32; 3]>;
type Matrix = [[f32; 24]; 24];

/// Die Würfelsteifigkeit zerfällt durch ihre drei Spiegelebenen in acht 3x3-Blöcke; das
/// spart drei Viertel der Rechnungen. Block `x` koppelt Richtung i im Muster `x ^ (1 << i)`.
fn bloecke(ke: &Matrix) -> [[[f32; 4]; 3]; 8] {
    let vz = |s: usize, c: usize| if (s & c).count_ones() % 2 == 1 { -1.0f32 } else { 1.0 };
    std::array::from_fn(|x| std::array::from_fn(|j| {
        let mut z = [0.0f32; 4];
        for i in 0..3 {
            let (s, t) = (x ^ 1 << i, x ^ 1 << j);
            for a in 0..8 {
                for b in 0..8 {
                    z[i] += vz(s, a) * ke[3 * a + i][3 * b + j] * vz(t, b) / 64.0;
                }
            }
        }
        z
    }))
}

/// Summen und Differenzen über alle acht Ecken (Walsh-Hadamard)
#[inline(always)]
fn falten(w: &mut [[f32; 4]; 8]) {
    for s in [1, 2, 4] {
        for a in 0..8 {
            if a & s == 0 {
                let (p, q) = (w[a], w[a | s]);
                w[a] = std::array::from_fn(|i| p[i] + q[i]);
                w[a | s] = std::array::from_fn(|i| p[i] - q[i]);
            }
        }
    }
}

/// Anteil der groben Ecke `b` an der Ecke `a` des Kindes `c`
fn anteil(c: usize, a: usize, b: usize) -> f32 {
    (0..3).map(|k| {
        let t = 0.5 * ((c >> k & 1) + (a >> k & 1)) as f32;
        if b >> k & 1 == 1 { t } else { 1.0 - t }
    }).product()
}

/// aus += e · Pᵀ K P für Kind `c`
fn hoch(k: &Matrix, c: usize, e: f32, aus: &mut Matrix) {
    let p: [[f32; 8]; 8] = std::array::from_fn(|a| std::array::from_fn(|b| anteil(c, a, b)));
    let mut kp = [[0.0f32; 24]; 24];
    for (z, k) in kp.iter_mut().zip(k) {
        for a in 0..8 {
            for b in 0..8 {
                (0..3).for_each(|j| z[3 * b + j] += k[3 * a + j] * p[a][b]);
            }
        }
    }
    for a in 0..8 {
        for b in (0..8).filter(|b| p[a][*b] != 0.0) {
            for i in 0..3 {
                aus[3 * b + i].iter_mut().zip(&kp[3 * a + i]).for_each(|(x, y)| *x += e * p[a][b] * y);
            }
        }
    }
}

fn knoten(n: [usize; 3]) -> usize { (n[0] + 1) * (n[1] + 1) * (n[2] + 1) }

/// Versatz der acht Ecken eines Elements in Knotennummern
pub fn ecken(n: [usize; 3]) -> [usize; 8] {
    let (y, z) = (n[0] + 1, (n[0] + 1) * (n[1] + 1));
    std::array::from_fn(|c| (c & 1) + y * (c >> 1 & 1) + z * (c >> 2))
}

fn punkt(a: &U, b: &U) -> f64 {
    a.iter().zip(b).map(|(x, y)| f64::from(x[0] * y[0] + x[1] * y[1] + x[2] * y[2])).sum()
}

impl Stufe {
    fn diagonale(&mut self, ke: &Matrix) {
        let mut d = vec![[0.0f32; 3]; knoten(self.n)];
        let v = ecken(self.n);
        for (z, (k, e)) in self.el.iter().enumerate() {
            let (m, e) = if self.k.is_empty() { (ke, *e) } else { (&self.k[z], 1.0) };
            for c in 0..8 {
                for i in 0..3 {
                    d[*k as usize + v[c]][i] += e * m[3 * c + i][3 * c + i];
                }
            }
        }
        let boden = 1e-7 * d.iter().map(|x| x[0]).fold(0.0, f32::max);
        for (k, x) in d.iter_mut().enumerate() {
            let fest = self.fest.get(k) == Some(&true) || x.iter().any(|x| *x <= boden);
            *x = x.map(|x| if fest { 0.0 } else { 1.0 / x });
        }
        self.dia = d;
    }

    /// y = K u (feste Knoten bleiben 0)
    fn mal(&self, bl: &[[[f32; 4]; 3]; 8], u: &U, y: &mut U) {
        y.iter_mut().for_each(|x| *x = [0.0; 3]);
        let v = ecken(self.n);
        if self.k.is_empty() {
            for (k, e) in &self.el {
                let k = *k as usize;
                let mut w: [[f32; 4]; 8] = std::array::from_fn(|c| {
                    let x = u[k + v[c]];
                    [x[0] * e, x[1] * e, x[2] * e, 0.0]
                });
                falten(&mut w);
                let mut r = [[0.0f32; 4]; 8];
                for (x, b) in bl.iter().enumerate() {
                    let q = [w[x ^ 1][0], w[x ^ 2][1], w[x ^ 4][2]];
                    let s: [f32; 4] = std::array::from_fn(|i| b[0][i] * q[0] + b[1][i] * q[1] + b[2][i] * q[2]);
                    r[x ^ 1][0] = s[0];
                    r[x ^ 2][1] = s[1];
                    r[x ^ 4][2] = s[2];
                }
                falten(&mut r);
                for c in 0..8 {
                    let z = &mut y[k + v[c]];
                    (0..3).for_each(|i| z[i] += r[c][i]);
                }
            }
        } else {
            for ((k, _), m) in self.el.iter().zip(&self.k) {
                let k = *k as usize;
                let mut r = [0.0f32; 24];
                for c in 0..8 {
                    let w = u[k + v[c]];
                    for i in 0..3 {
                        r.iter_mut().zip(&m[3 * c + i]).for_each(|(r, m)| *r += m * w[i]);
                    }
                }
                for c in 0..8 {
                    let z = &mut y[k + v[c]];
                    (0..3).for_each(|i| z[i] += r[3 * c + i]);
                }
            }
        }
        for (x, d) in y.iter_mut().zip(&self.dia) {
            if d[0] == 0.0 {
                *x = [0.0; 3];
            }
        }
    }
}

pub struct Loeser {
    ke: Matrix,
    bl: [[[f32; 4]; 3]; 8],
    /// Pᵀ K P der acht Kinder eines freien Würfels
    kinder: Vec<Matrix>,
    stufen: Vec<Stufe>,
    /// Cholesky-Zerlegung der gröbsten Stufe (Zeile für Zeile) und ihre freien Freiheitsgrade
    grob: Vec<f64>,
    frei: Vec<(u32, u8)>,
}

const DAEMPFUNG: f32 = 0.55;

impl Loeser {
    /// `aktiv`: erste Knoten der Elemente im Bauteil, `fest`: je Knoten.
    pub fn neu(n: [usize; 3], aktiv: &[u32], fest: Vec<bool>) -> Loeser {
        let mut stufen = vec![Stufe { n, el: aktiv.iter().map(|k| (*k, 0.0)).collect(), k: Vec::new(), oben: Vec::new(), dia: Vec::new(), fest }];
        while knoten(stufen.last().unwrap().n) > 300 {
            let f = stufen.last_mut().unwrap();
            let m = f.n.map(|x| x.div_ceil(2));
            let (gy, gz) = (m[0] + 1, (m[0] + 1) * (m[1] + 1));
            let (fy, fz) = (f.n[0] + 1, (f.n[0] + 1) * (f.n[1] + 1));
            let mut nr = vec![u32::MAX; knoten(m)];
            let mut el = Vec::new();
            for (k, _) in &f.el {
                let k = *k as usize;
                let (x, y, z) = (k % fy, k % fz / fy, k / fz);
                let g = x / 2 + gy * (y / 2) + gz * (z / 2);
                if nr[g] == u32::MAX {
                    nr[g] = el.len() as u32;
                    el.push((g as u32, 0.0));
                }
                f.oben.push((nr[g], (x & 1 | (y & 1) << 1 | (z & 1) << 2) as u8));
            }
            let k = vec![[[0.0; 24]; 24]; el.len()];
            stufen.push(Stufe { n: m, el, k, oben: Vec::new(), dia: Vec::new(), fest: Vec::new() });
        }
        let ke = steifigkeit(0.33);
        let kinder = (0..8).map(|c| {
            let mut m = [[0.0; 24]; 24];
            hoch(&ke, c, 1.0, &mut m);
            m
        }).collect();
        Loeser { ke, bl: bloecke(&ke), kinder, stufen, grob: Vec::new(), frei: Vec::new() }
    }

    /// Neue Steifigkeiten der Elemente (E mal Kantenlänge), in der Reihenfolge von `aktiv`.
    pub fn setzen(&mut self, e: &[f32]) {
        for (x, e) in self.stufen[0].el.iter_mut().zip(e) {
            x.1 = *e;
        }
        let ke = self.ke;
        for s in 1..self.stufen.len() {
            let (a, b) = self.stufen.split_at_mut(s);
            let (f, g) = (&a[s - 1], &mut b[0]);
            g.k.iter_mut().for_each(|k| *k = [[0.0; 24]; 24]);
            let v = ecken(f.n);
            for (z, ((k, e), (o, c))) in f.el.iter().zip(&f.oben).enumerate() {
                let (ziel, c) = (&mut g.k[*o as usize], *c as usize);
                if s > 1 {
                    hoch(&f.k[z], c, 1.0, ziel);
                } else if v.iter().any(|v| f.fest[*k as usize + v]) {
                    // Feste Knoten herausnehmen, damit auch die groben Stufen davon wissen
                    let mut m = ke;
                    for i in 0..24 {
                        for j in 0..24 {
                            if f.fest[*k as usize + v[i / 3]] || f.fest[*k as usize + v[j / 3]] {
                                m[i][j] = 0.0;
                            }
                        }
                    }
                    hoch(&m, c, *e, ziel);
                } else {
                    for (x, y) in ziel.iter_mut().zip(&self.kinder[c]) {
                        x.iter_mut().zip(y).for_each(|(x, y)| *x += e * y);
                    }
                }
            }
        }
        self.stufen.iter_mut().for_each(|s| s.diagonale(&ke));
        self.zerlegen();
    }

    fn zerlegen(&mut self) {
        let s = self.stufen.last().unwrap();
        self.frei = (0..s.dia.len()).flat_map(|k| (0..3).map(move |i| (k, i)))
            .filter(|(k, i)| s.dia[*k][*i] != 0.0).map(|(k, i)| (k as u32, i as u8)).collect();
        let n = self.frei.len();
        let mut nr = vec![usize::MAX; 3 * s.dia.len()];
        for (z, (k, i)) in self.frei.iter().enumerate() {
            nr[3 * *k as usize + *i as usize] = z;
        }
        let mut a = vec![0.0f64; n * n];
        let v = ecken(s.n);
        for (z0, (k, e)) in s.el.iter().enumerate() {
            let (m, e) = if s.k.is_empty() { (&self.ke, *e) } else { (&s.k[z0], 1.0) };
            for r in 0..24 {
                let z = nr[3 * (*k as usize + v[r / 3]) + r % 3];
                if z == usize::MAX {
                    continue;
                }
                for c in 0..24 {
                    let q = nr[3 * (*k as usize + v[c / 3]) + c % 3];
                    if q <= z {
                        a[z * n + q] += f64::from(e * m[r][c]);
                    }
                }
            }
        }
        for i in 0..n {
            a[i * n + i] *= 1.0 + 1e-5;
            for j in 0..=i {
                let (zi, zj) = (&a[i * n..i * n + j], &a[j * n..j * n + j]);
                let s: f64 = zi.iter().zip(zj).map(|(x, y)| x * y).sum();
                let w = a[i * n + j] - s;
                a[i * n + j] = if i == j { w.max(1e-12).sqrt() } else { w / a[j * n + j] };
            }
        }
        self.grob = a;
    }

    fn grob_loesen(&self, r: &U, x: &mut U) {
        let n = self.frei.len();
        let mut b: Vec<f64> = self.frei.iter().map(|(k, i)| f64::from(r[*k as usize][*i as usize])).collect();
        for i in 0..n {
            let s: f64 = self.grob[i * n..i * n + i].iter().zip(&b).map(|(a, b)| a * b).sum();
            b[i] = (b[i] - s) / self.grob[i * n + i];
        }
        for i in (0..n).rev() {
            b[i] /= self.grob[i * n + i];
            let w = b[i];
            for j in 0..i {
                b[j] -= self.grob[i * n + j] * w;
            }
        }
        x.iter_mut().for_each(|x| *x = [0.0; 3]);
        for ((k, i), w) in self.frei.iter().zip(b) {
            x[*k as usize][*i as usize] = w as f32;
        }
    }

    /// Ein V-Zyklus: x ≈ K⁻¹ r
    fn zyklus(&self, s: usize, r: &U) -> U {
        let st = &self.stufen[s];
        let mut x = vec![[0.0f32; 3]; r.len()];
        if s + 1 == self.stufen.len() {
            self.grob_loesen(r, &mut x);
            return x;
        }
        let mut t = vec![[0.0f32; 3]; r.len()];
        for ((x, r), d) in x.iter_mut().zip(r).zip(&st.dia) {
            *x = [0, 1, 2].map(|i| DAEMPFUNG * d[i] * r[i]);
        }
        let glaetten = |x: &mut U, t: &mut U| {
            st.mal(&self.bl, x, t);
            for (((x, t), r), d) in x.iter_mut().zip(t.iter()).zip(r).zip(&st.dia) {
                (0..3).for_each(|i| x[i] += DAEMPFUNG * d[i] * (r[i] - t[i]));
            }
        };
        glaetten(&mut x, &mut t);
        st.mal(&self.bl, &x, &mut t);
        let g = &self.stufen[s + 1];
        let mut rg = vec![[0.0f32; 3]; knoten(g.n)];
        self.verbinden(s, |f, k, w| {
            if st.dia[f][0] != 0.0 {
                (0..3).for_each(|i| rg[k][i] += w * (r[f][i] - t[f][i]));
            }
        });
        for (x, d) in rg.iter_mut().zip(&g.dia) {
            if d[0] == 0.0 {
                *x = [0.0; 3];
            }
        }
        let xg = self.zyklus(s + 1, &rg);
        self.verbinden(s, |f, k, w| {
            if st.dia[f][0] != 0.0 {
                (0..3).for_each(|i| x[f][i] += w * xg[k][i]);
            }
        });
        glaetten(&mut x, &mut t);
        glaetten(&mut x, &mut t);
        x
    }

    /// Ruft für jeden feinen Knoten seine groben Nachbarn mit Gewicht auf.
    fn verbinden(&self, s: usize, mut tun: impl FnMut(usize, usize, f32)) {
        let (f, g) = (self.stufen[s].n, self.stufen[s + 1].n);
        let (gy, gz) = (g[0] + 1, (g[0] + 1) * (g[1] + 1));
        let mut z = 0;
        for k in 0..=f[2] {
            for j in 0..=f[1] {
                for i in 0..=f[0] {
                    let w = 1.0 / (1 << ((i & 1) + (j & 1) + (k & 1))) as f32;
                    for c in k / 2..=k.div_ceil(2) {
                        for b in j / 2..=j.div_ceil(2) {
                            for a in i / 2..=i.div_ceil(2) {
                                tun(z, a + gy * b + gz * c, w);
                            }
                        }
                    }
                    z += 1;
                }
            }
        }
    }

    /// Löst K u = f ab der Näherung `u`. Liefert die Zahl der Schritte und den Restfehler.
    pub fn loesen(&self, f: &U, u: &mut U, genau: f64, hoechstens: usize) -> (usize, f64) {
        let st = &self.stufen[0];
        let mut t = vec![[0.0f32; 3]; f.len()];
        st.mal(&self.bl, u, &mut t);
        let mut r: U = f.iter().zip(&t).zip(&st.dia)
            .map(|((f, t), d)| if d[0] == 0.0 { [0.0; 3] } else { [0, 1, 2].map(|i| f[i] - t[i]) }).collect();
        let ziel = punkt(f, f).sqrt().max(1e-30);
        let mut p: U = Vec::new();
        let mut alt = 1.0;
        for schritt in 0..hoechstens {
            let rest = punkt(&r, &r).sqrt() / ziel;
            if rest < genau {
                return (schritt, rest);
            }
            let z = self.zyklus(0, &r);
            let rz = punkt(&r, &z);
            if p.is_empty() {
                p = z;
            } else {
                let b = (rz / alt) as f32;
                p.iter_mut().zip(&z).for_each(|(p, z)| (0..3).for_each(|i| p[i] = z[i] + b * p[i]));
            }
            alt = rz;
            st.mal(&self.bl, &p, &mut t);
            let a = (rz / punkt(&p, &t).max(1e-300)) as f32;
            for i in 0..u.len() {
                for k in 0..3 {
                    u[i][k] += a * p[i][k];
                    r[i][k] -= a * t[i][k];
                }
            }
        }
        (hoechstens, punkt(&r, &r).sqrt() / ziel)
    }

    /// Verformungsenergie je Element bei Steifigkeit 1: uᵀ K₀ u
    pub fn energie(&self, u: &U) -> Vec<f32> {
        let st = &self.stufen[0];
        let v = ecken(st.n);
        st.el.iter().map(|(k, _)| {
            let w: [f32; 24] = std::array::from_fn(|i| u[*k as usize + v[i / 3]][i % 3]);
            let mut r = [0.0f32; 24];
            for i in 0..24 {
                for j in 0..24 {
                    r[j] += self.ke[i][j] * w[i];
                }
            }
            r.iter().zip(&w).map(|(a, b)| a * b).sum::<f32>().max(0.0)
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balken(n: [usize; 3], e: impl Fn(usize) -> f32) -> (Loeser, U, Vec<u32>) {
        let (y, z) = (n[0] + 1, (n[0] + 1) * (n[1] + 1));
        let aktiv: Vec<u32> = (0..n[2]).flat_map(|k| (0..n[1]).flat_map(move |j| (0..n[0]).map(move |i| (i + y * j + z * k) as u32))).collect();
        let fest = (0..knoten(n)).map(|k| k % y == 0).collect();
        let mut l = Loeser::neu(n, &aktiv, fest);
        l.setzen(&(0..aktiv.len()).map(e).collect::<Vec<_>>());
        let mut f = vec![[0.0; 3]; knoten(n)];
        let ende: Vec<usize> = (0..knoten(n)).filter(|k| k % y == n[0]).collect();
        ende.iter().for_each(|k| f[*k][2] = 1.0 / ende.len() as f32);
        (l, f, aktiv)
    }

    /// Kragbalken gegen die Balkentheorie: w = F L³ / (3 E I) plus Schubanteil
    #[test]
    fn kragbalken() {
        let (l, f, _) = balken([64, 8, 8], |_| 1.0);
        let mut u = vec![[0.0; 3]; f.len()];
        let (n, r) = l.loesen(&f, &mut u, 1e-5, 200);
        let ist = u.iter().map(|x| x[2]).fold(0.0, f32::max);
        let soll = 64f32.powi(3) / (3.0 * 8f32.powi(4) / 12.0) + 64.0 * 1.2 * 2.0 * 1.33 / 64.0;
        println!("Schritte {n}, Rest {r:.1e}, Durchbiegung {ist} statt {soll}");
        assert!((ist / soll - 1.0).abs() < 0.04 && n < 40);
    }

    /// Die gefaltete Rechnung muss dasselbe liefern wie die volle 24x24-Matrix.
    #[test]
    fn falten_ist_genau() {
        let mut l = Loeser::neu([1, 1, 1], &[0], vec![false; 8]);
        l.setzen(&[2.0]);
        let u: U = (0..8).map(|i| [0, 1, 2].map(|k| ((i * 7 + k * 5) % 11) as f32 - 4.0)).collect();
        let mut y = vec![[0.0; 3]; 8];
        l.stufen[0].mal(&l.bl, &u, &mut y);
        for i in 0..24 {
            let soll: f32 = (0..24).map(|j| 2.0 * l.ke[i][j] * u[j / 3][j % 3]).sum();
            assert!((y[i / 3][i % 3] - soll).abs() < 1e-4, "{i}: {} {soll}", y[i / 3][i % 3]);
        }
    }

    /// Auch mit fast leeren Bereichen (wie in der Optimierung) muss es schnell gehen.
    #[test]
    fn grosser_kontrast() {
        let (l, f, _) = balken([48, 24, 24], |i| if (i / 5 + i / 240 + i / 5760) % 3 == 0 { 1e-4 } else { 1.0 });
        let mut u = vec![[0.0; 3]; f.len()];
        let t = std::time::Instant::now();
        let (n, r) = l.loesen(&f, &mut u, 1e-3, 300);
        println!("Schritte {n}, Rest {r:.1e}, {:?}", t.elapsed());
        assert!(n < 150 && r < 1e-3);
    }
}
