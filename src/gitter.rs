//! Die Gitterarten: jede liefert den Abstand eines Punktes zur Wandmitte bzw. Stabachse.

use std::f32::consts::TAU;

pub type V = [f32; 3];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Art { Gyroid, Diamant, SchwarzP, Waben, Wuerfel, Raumdiagonal, Oktett, Voronoi, Schaum }

impl Art {
    pub fn aus(name: &str) -> Option<Art> {
        Some(match name {
            "gyroid" => Art::Gyroid,
            "diamant" => Art::Diamant,
            "schwarz_p" => Art::SchwarzP,
            "waben" => Art::Waben,
            "wuerfel" => Art::Wuerfel,
            "raumdiagonal" => Art::Raumdiagonal,
            "oktett" => Art::Oktett,
            "voronoi" => Art::Voronoi,
            "schaum" => Art::Schaum,
            _ => return None,
        })
    }
}

pub struct Gitter {
    pub art: Art,
    pub zelle: f32,
    /// Richtung der Wabenröhren: 0 = X, 1 = Y, 2 = Z
    pub achse: usize,
    pub mitte: V,
    pub startwert: u32,
}

/// Streben des Oktett-Gitters in der gefalteten Achtelzelle (Punkt, Richtung mal Wurzel 2)
const OKTETT: [(V, V); 6] = [
    ([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
    ([0.0, 0.0, 0.0], [1.0, 0.0, 1.0]),
    ([0.0, 0.0, 0.0], [0.0, 1.0, 1.0]),
    ([0.5, 0.5, 0.0], [0.0, -1.0, 1.0]),
    ([0.5, 0.5, 0.0], [-1.0, 0.0, 1.0]),
    ([0.5, 0.0, 0.5], [-1.0, 1.0, 0.0]),
];

fn streu(x: i32, y: i32, z: i32, s: u32) -> V {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ s.wrapping_mul(0x9e37_79b9);
    let mut naechste = || {
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846c_a68b);
        h ^= h >> 16;
        h = h.wrapping_add(0x9e37_79b9);
        (h >> 8) as f32 / 16_777_216.0
    };
    [naechste(), naechste(), naechste()]
}

impl Gitter {
    /// Abstand (mm) zur Mittelfläche der Wand oder zur Achse des Stabs.
    pub fn abstand(&self, p: V) -> f32 {
        let z = self.zelle;
        let q = [(p[0] - self.mitte[0]) / z, (p[1] - self.mitte[1]) / z, (p[2] - self.mitte[2]) / z];
        // Zur nächsten ganzen Zahl: 0 an den Zellecken, 0,5 in der Zellmitte
        let falten = |v: V| v.map(|x| (x - x.round()).abs());
        match self.art {
            Art::Gyroid | Art::Diamant | Art::SchwarzP => {
                let [(sx, cx), (sy, cy), (sz, cz)] = q.map(|x| (x.fract() * TAU).sin_cos());
                let (g, d) = match self.art {
                    Art::Gyroid => (
                        sx * cy + sy * cz + sz * cx,
                        [cx * cy - sz * sx, cy * cz - sx * sy, cz * cx - sy * sz],
                    ),
                    Art::SchwarzP => (cx + cy + cz, [-sx, -sy, -sz]),
                    _ => (
                        sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz,
                        [
                            cx * sy * sz + cx * cy * cz - sx * sy * cz - sx * cy * sz,
                            sx * cy * sz - sx * sy * cz + cx * cy * cz - cx * sy * sz,
                            sx * sy * cz - sx * cy * sz - cx * sy * sz + cx * cy * cz,
                        ],
                    ),
                };
                let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                g.abs() / n.max(0.4) * z / TAU
            }
            Art::Waben => {
                let (a, b) = (q[(self.achse + 1) % 3], q[(self.achse + 2) % 3]);
                // Zwei versetzte Rechteckraster ergeben die Mitten der Sechsecke (Schlüsselweite 1)
                let r = 3.0_f32.sqrt();
                let m = |u: f32, v: f32| [u - u.round(), v - (v / r).round() * r];
                let (e, f) = (m(a, b), m(a + 0.5, b + r / 2.0));
                let c = if e[0] * e[0] + e[1] * e[1] < f[0] * f[0] + f[1] * f[1] { e } else { f };
                let w = c[0].abs().max(c[0].abs() * 0.5 + c[1].abs() * r / 2.0);
                (0.5 - w) * z
            }
            Art::Wuerfel => {
                let f = falten(q);
                f[0].hypot(f[1]).min(f[1].hypot(f[2])).min(f[0].hypot(f[2])) * z
            }
            Art::Raumdiagonal => {
                let f = falten(q);
                let m = (f[0] + f[1] + f[2]) / 3.0;
                ((f[0] - m).powi(2) + (f[1] - m).powi(2) + (f[2] - m).powi(2)).sqrt() * z
            }
            Art::Oktett => {
                let f = falten(q);
                let mut b = f32::MAX;
                for (o, d) in OKTETT {
                    let v = [f[0] - o[0], f[1] - o[1], f[2] - o[2]];
                    let l = (v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) * 0.5;
                    let e = v[0] * v[0] + v[1] * v[1] + v[2] * v[2] - 2.0 * l * l;
                    b = b.min(e);
                }
                b.max(0.0).sqrt() * z
            }
            Art::Voronoi | Art::Schaum => {
                let g = q.map(|x| x.floor() as i32);
                let mut pkt = [[0.0_f32; 3]; 27];
                let (mut nah, mut best, mut n) = (0, f32::MAX, 0);
                for k in -1..=1 {
                    for j in -1..=1 {
                        for i in -1..=1 {
                            let (x, y, w) = (g[0] + i, g[1] + j, g[2] + k);
                            let s = streu(x, y, w, self.startwert);
                            // Vom Punkt q aus gesehen
                            let v = [
                                x as f32 + 0.15 + 0.7 * s[0] - q[0],
                                y as f32 + 0.15 + 0.7 * s[1] - q[1],
                                w as f32 + 0.15 + 0.7 * s[2] - q[2],
                            ];
                            let d = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                            if d < best {
                                (best, nah) = (d, n);
                            }
                            pkt[n] = v;
                            n += 1;
                        }
                    }
                }
                let a = pkt[nah];
                let (mut d1, mut d2) = (f32::MAX, f32::MAX);
                for (i, b) in pkt.iter().enumerate() {
                    if i == nah {
                        continue;
                    }
                    let r = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let l = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                    let d = ((a[0] + b[0]) * r[0] + (a[1] + b[1]) * r[1] + (a[2] + b[2]) * r[2]) / (2.0 * l);
                    if d < d1 {
                        (d2, d1) = (d1, d);
                    } else if d < d2 {
                        d2 = d;
                    }
                }
                (if self.art == Art::Schaum { d1 } else { d1.hypot(d2) }) * z
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waben_und_staebe() {
        let g = |art| Gitter { art, zelle: 10.0, achse: 2, mitte: [0.0; 3], startwert: 1 };
        // Mitte eines Sechsecks: halbe Schlüsselweite bis zur Wand
        assert!((g(Art::Waben).abstand([0.0, 0.0, 3.0]) - 5.0).abs() < 1e-3);
        assert!(g(Art::Waben).abstand([5.0, 0.0, 3.0]).abs() < 1e-3);
        assert!(g(Art::Wuerfel).abstand([3.0, 0.0, 0.0]).abs() < 1e-3);
        assert!((g(Art::Wuerfel).abstand([5.0, 5.0, 5.0]) - 50f32.sqrt()).abs() < 1e-3);
        assert!(g(Art::Raumdiagonal).abstand([2.0, 2.0, -2.0]).abs() < 1e-3);
        assert!(g(Art::Oktett).abstand([3.0, 3.0, 0.0]).abs() < 1e-3);
        assert!(g(Art::Oktett).abstand([5.0, 2.0, 3.0]).abs() < 1e-3);
    }
}
