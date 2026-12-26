//! Abstandsfeld des Bauteils, Oberfläche aus dem Feld (Marching Cubes) und Netzausgabe.

use crate::gitter::V;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn sub(a: V, b: V) -> V { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
pub fn dot(a: V, b: V) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
pub fn kreuz(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[derive(Default, Clone)]
pub struct Netz {
    pub p: Vec<V>,
    pub d: Vec<[u32; 3]>,
}

impl Netz {
    pub fn volumen(&self) -> f64 { self.d.iter().map(|t| self.teilvolumen(t)).sum() }

    fn teilvolumen(&self, t: &[u32; 3]) -> f64 {
        let [a, b, c] = t.map(|i| self.p[i as usize].map(f64::from));
        (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
    }

    pub fn kasten(&self) -> (V, V) {
        let mut k = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &self.p {
            for i in 0..3 {
                k.0[i] = k.0[i].min(p[i]);
                k.1[i] = k.1[i].max(p[i]);
            }
        }
        k
    }

    pub fn umdrehen(&mut self) { self.d.iter_mut().for_each(|t| t.swap(1, 2)); }

    pub fn ecken(&self, i: usize) -> [V; 3] { self.d[i].map(|k| self.p[k as usize]) }

    pub fn normale(&self, i: usize) -> V {
        let [a, b, c] = self.ecken(i);
        let n = kreuz(sub(b, a), sub(c, a));
        let l = dot(n, n).sqrt().max(1e-20);
        n.map(|x| x / l)
    }

    pub fn inhalt(&self, wahl: &[usize]) -> f64 {
        wahl.iter().map(|&i| {
            let [a, b, c] = self.ecken(i);
            let n = kreuz(sub(b, a), sub(c, a));
            0.5 * f64::from(dot(n, n)).sqrt()
        }).sum()
    }

    pub fn mitte(&self, i: usize) -> V {
        let [a, b, c] = self.ecken(i);
        [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0)
    }

    /// Alle Dreiecke, die vom Punkt aus ohne Knick (Kosinus unter `knick`) erreichbar sind.
    pub fn zusammenhang(&self, o: V, knick: f32) -> Vec<usize> {
        let mut kanten: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, t) in self.d.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                kanten.entry((a.min(b), a.max(b))).or_default().push(i);
            }
        }
        let Some(s) = (0..self.d.len())
            .min_by(|a, b| punkt_dreieck(o, &self.ecken(*a)).total_cmp(&punkt_dreieck(o, &self.ecken(*b))))
        else { return Vec::new() };
        let mut drin = vec![false; self.d.len()];
        drin[s] = true;
        let mut liste = vec![s];
        let mut z = 0;
        while z < liste.len() {
            let i = liste[z];
            z += 1;
            let n = self.normale(i);
            for k in 0..3 {
                let (a, b) = (self.d[i][k], self.d[i][(k + 1) % 3]);
                for &j in &kanten[&(a.min(b), a.max(b))] {
                    if !drin[j] && dot(n, self.normale(j)) > knick {
                        drin[j] = true;
                        liste.push(j);
                    }
                }
            }
        }
        liste
    }

    /// Lochböden zur (sortierten) Auswahl: Flächenstücke, die ringsum nur an gewählte Dreiecke
    /// stoßen, und das überall als Innenecke. So gehört zur Lochwand auch der Grund des Lochs.
    pub fn boeden(&self, wahl: &[usize]) -> Vec<usize> {
        let mut kanten: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, t) in self.d.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                kanten.entry((a.min(b), a.max(b))).or_default().push(i);
            }
        }
        let mut gesehen = vec![false; self.d.len()];
        wahl.iter().for_each(|i| gesehen[*i] = true);
        let mut aus = Vec::new();
        for s in 0..self.d.len() {
            if gesehen[s] {
                continue;
            }
            gesehen[s] = true;
            let (mut stueck, mut z, mut innen, mut rand) = (vec![s], 0, true, false);
            while z < stueck.len() {
                let i = stueck[z];
                z += 1;
                for k in 0..3 {
                    let (a, b) = (self.d[i][k], self.d[i][(k + 1) % 3]);
                    for &j in kanten[&(a.min(b), a.max(b))].iter().filter(|j| **j != i) {
                        if wahl.binary_search(&j).is_ok() {
                            rand = true;
                            innen &= dot(self.normale(i), sub(self.mitte(j), self.p[a as usize])) > 0.0;
                        } else if !gesehen[j] {
                            gesehen[j] = true;
                            stueck.push(j);
                        }
                    }
                }
            }
            if rand && innen {
                aus.extend(stueck);
            }
        }
        aus
    }

    /// Hat jede Kante genau zwei gegenläufige Dreiecke?
    pub fn geschlossen(&self) -> bool {
        let mut k: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &self.d {
            for i in 0..3 {
                *k.entry((t[i], t[(i + 1) % 3])).or_default() += 1;
            }
        }
        !self.d.is_empty() && k.iter().all(|(e, n)| *n == 1 && k.get(&(e.1, e.0)) == Some(&1))
    }

    pub fn anhaengen(&mut self, b: Netz) {
        let n = self.p.len() as u32;
        self.p.extend(b.p);
        self.d.extend(b.d.into_iter().map(|t| t.map(|i| i + n)));
    }

    /// Teilt in zusammenhängende Schalen und behält nur die, für die `behalten` ja sagt.
    /// Bekommt je Schale (Volumen, Kasten).
    pub fn schalen_filtern(&mut self, behalten: impl Fn(&[(f64, V, V)]) -> Vec<bool>) {
        let mut eltern: Vec<u32> = (0..self.p.len() as u32).collect();
        fn wurzel(e: &mut [u32], mut i: u32) -> u32 {
            while e[i as usize] != i {
                e[i as usize] = e[e[i as usize] as usize];
                i = e[i as usize];
            }
            i
        }
        for t in &self.d {
            let a = wurzel(&mut eltern, t[0]);
            for k in 1..3 {
                let b = wurzel(&mut eltern, t[k]);
                eltern[b as usize] = a;
            }
        }
        let mut nummer: HashMap<u32, usize> = HashMap::new();
        let mut schalen: Vec<(f64, V, V)> = Vec::new();
        let mut zu = Vec::with_capacity(self.d.len());
        for t in &self.d {
            let w = wurzel(&mut eltern, t[0]);
            let n = *nummer.entry(w).or_insert_with(|| {
                schalen.push((0.0, [f32::MAX; 3], [f32::MIN; 3]));
                schalen.len() - 1
            });
            schalen[n].0 += self.teilvolumen(t);
            for i in t {
                for k in 0..3 {
                    schalen[n].1[k] = schalen[n].1[k].min(self.p[*i as usize][k]);
                    schalen[n].2[k] = schalen[n].2[k].max(self.p[*i as usize][k]);
                }
            }
            zu.push(n as u32);
        }
        let ja = behalten(&schalen);
        if ja.iter().all(|x| *x) {
            return;
        }
        let mut i = 0;
        self.d.retain(|_| {
            i += 1;
            ja[zu[i - 1] as usize]
        });
        let mut neu = vec![u32::MAX; self.p.len()];
        let mut p = Vec::new();
        for t in &mut self.d {
            for k in t {
                let alt = *k as usize;
                if neu[alt] == u32::MAX {
                    neu[alt] = p.len() as u32;
                    p.push(self.p[alt]);
                }
                *k = neu[alt];
            }
        }
        self.p = p;
    }

    /// glTF mit den Daten in mehreren kleinen Dateien, denn ein Plugin darf je Datei höchstens
    /// 1 MB schreiben. Liefert (Beschreibung, Datendateien `<stamm>-1.bin`, `<stamm>-2.bin` …).
    pub fn gltf(&self, name: &str, stamm: &str) -> (Value, Vec<Vec<u8>>) {
        gltf_viele(&[(name.to_string(), self, None)], stamm)
    }
}

/// Dasselbe für mehrere Körper (Name, Netz, Farbe) in einer Beschreibung.
pub fn gltf_viele(koerper: &[(String, &Netz, Option<[f32; 3]>)], stamm: &str) -> (Value, Vec<Vec<u8>>) {
    const PLATZ: usize = 1_000_000;
    let mut dateien = Vec::new();
    let (mut puffer, mut sichten, mut zugriffe) = (Vec::new(), Vec::new(), Vec::new());
    let (mut netze, mut stoffe) = (Vec::new(), Vec::new());
    for (name, netz, farbe) in koerper {
        let mut teile = Vec::new();
        let mut platz: Vec<u32> = vec![u32::MAX; netz.p.len()];
        let mut i = 0;
        while i < netz.d.len() {
            let (mut punkte, mut ecken): (Vec<u32>, Vec<u16>) = (Vec::new(), Vec::new());
            while i < netz.d.len() && punkte.len() < 65_000 && punkte.len() * 12 + ecken.len() * 2 < PLATZ {
                for k in netz.d[i] {
                    if platz[k as usize] == u32::MAX {
                        platz[k as usize] = punkte.len() as u32;
                        punkte.push(k);
                    }
                    ecken.push(platz[k as usize] as u16);
                }
                i += 1;
            }
            let mut daten = Vec::with_capacity(punkte.len() * 12 + ecken.len() * 2);
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for k in &punkte {
                platz[*k as usize] = u32::MAX;
                // glTF rechnet in Metern
                let p = netz.p[*k as usize].map(|x| x / 1000.0);
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                    daten.extend_from_slice(&p[a].to_le_bytes());
                }
            }
            let grenze = daten.len();
            ecken.iter().for_each(|e| daten.extend_from_slice(&e.to_le_bytes()));
            let n = dateien.len();
            puffer.push(json!({"uri": format!("{stamm}-{}.bin", n + 1), "byteLength": daten.len()}));
            sichten.push(json!({"buffer": n, "byteOffset": 0, "byteLength": grenze}));
            sichten.push(json!({"buffer": n, "byteOffset": grenze, "byteLength": daten.len() - grenze}));
            zugriffe.push(json!({"bufferView": 2 * n, "componentType": 5126, "count": punkte.len(), "type": "VEC3", "min": lo, "max": hi}));
            zugriffe.push(json!({"bufferView": 2 * n + 1, "componentType": 5123, "count": ecken.len(), "type": "SCALAR"}));
            let mut stueck = json!({"attributes": {"POSITION": 2 * n}, "indices": 2 * n + 1});
            if farbe.is_some() {
                stueck["material"] = json!(stoffe.len());
            }
            teile.push(stueck);
            dateien.push(daten);
        }
        if let Some([r, g, b]) = farbe {
            stoffe.push(json!({"name": name, "pbrMetallicRoughness": {"baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8}}));
        }
        netze.push(json!({"name": name, "primitives": teile}));
    }
    let mut kopf = json!({
        "asset": {"version": "2.0", "generator": "Formwerk"},
        "scene": 0, "scenes": [{"nodes": (0..netze.len()).collect::<Vec<_>>()}],
        "nodes": (0..netze.len()).map(|i| json!({"mesh": i})).collect::<Vec<_>>(),
        "meshes": netze, "buffers": puffer, "bufferViews": sichten, "accessors": zugriffe
    });
    if !stoffe.is_empty() {
        kopf["materials"] = json!(stoffe);
    }
    (kopf, dateien)
}

/// Quadrat des Abstands von p zum Dreieck.
pub fn punkt_dreieck(p: V, t: &[V; 3]) -> f32 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let q2 = |v: V| dot(v, v);
    let von = |o: V, r: V, s: f32| q2([p[0] - o[0] - r[0] * s, p[1] - o[1] - r[1] * s, p[2] - o[2] - r[2] * s]);
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return q2(ap);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return q2(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return von(a, ab, d1 / (d1 - d3));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return q2(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return von(a, ac, d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return von(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let n = kreuz(ab, ac);
    let h = dot(ap, n);
    h * h / dot(n, n).max(1e-30)
}

/// Gleichmäßiges Raster um einen Kasten.
#[derive(Clone, Copy)]
pub struct Raster {
    pub o: V,
    pub h: f32,
    pub n: [usize; 3],
}

impl Raster {
    pub fn um(kasten: (V, V), h: f32) -> Raster {
        // Krumme Verschiebung: so liegt keine ebene Fläche genau auf den Rasterpunkten
        let v = [0.437, 0.391, 0.463];
        let o = [0, 1, 2].map(|k| kasten.0[k] - h * (1.0 + v[k]));
        let n = [0, 1, 2].map(|k| ((kasten.1[k] - o[k]) / h).ceil() as usize + 2);
        Raster { o, h, n }
    }
    pub fn anzahl(&self) -> usize { self.n[0] * self.n[1] * self.n[2] }
    pub fn ort(&self, i: usize, j: usize, k: usize) -> V {
        [self.o[0] + i as f32 * self.h, self.o[1] + j as f32 * self.h, self.o[2] + k as f32 * self.h]
    }

    /// Abstand jedes Rasterpunkts zum nächsten Dreieck: genau nahe der Fläche, dann wird
    /// das jeweils nächste Dreieck von Nachbar zu Nachbar weitergereicht. Liefert auch dessen Nummer.
    pub fn abstand(&self, tri: &[[V; 3]]) -> (Vec<f32>, Vec<u16>) {
        let [nx, ny, nz] = self.n;
        let mut d = vec![f32::MAX; self.anzahl()];
        let mut wer = vec![u16::MAX; self.anzahl()];
        // Große schräge Dreiecke stückweise: ihr Kasten wäre sonst fast der ganze Raum
        let mut offen: Vec<(usize, [V; 3])> = tri.iter().copied().enumerate().rev().collect();
        while let Some((t, s)) = offen.pop() {
            let zellen: f32 = (0..3).map(|k| {
                let (lo, hi) = (s[0][k].min(s[1][k]).min(s[2][k]), s[0][k].max(s[1][k]).max(s[2][k]));
                (hi - lo) / self.h + 2.0
            }).product();
            if zellen > 200_000.0 {
                let lang = |i: usize| { let v = sub(s[(i + 1) % 3], s[i]); dot(v, v) };
                let i = (0..3).max_by(|a, b| lang(*a).total_cmp(&lang(*b))).unwrap_or(0);
                let (a, b, c) = (s[i], s[(i + 1) % 3], s[(i + 2) % 3]);
                let m = [0, 1, 2].map(|k| 0.5 * (a[k] + b[k]));
                offen.extend([(t, [a, m, c]), (t, [m, b, c])]);
                continue;
            }
            let (e, ganz) = (&s, &tri[t]);
            let g = |k: usize| {
                let lo = e[0][k].min(e[1][k]).min(e[2][k]);
                let hi = e[0][k].max(e[1][k]).max(e[2][k]);
                let a = ((lo - self.o[k]) / self.h - 1.05).ceil().max(0.0) as usize;
                let b = ((hi - self.o[k]) / self.h + 1.05).floor().max(0.0) as usize;
                a..(b + 1).min(self.n[k])
            };
            for k in g(2) {
                for j in g(1) {
                    for i in g(0) {
                        let z = i + nx * (j + ny * k);
                        let q = punkt_dreieck(self.ort(i, j, k), ganz);
                        if q < d[z] {
                            d[z] = q;
                            wer[z] = t as u16;
                        }
                    }
                }
            }
        }
        for lauf in 0..8 {
            let r = |n: usize, x: usize, rueck: bool| if rueck { n - 1 - x } else { x };
            let (rx, ry, rz) = (lauf & 1 != 0, lauf & 2 != 0, lauf & 4 != 0);
            for k0 in 0..nz {
                let k = r(nz, k0, rz);
                for j0 in 0..ny {
                    let j = r(ny, j0, ry);
                    for i0 in 0..nx {
                        let i = r(nx, i0, rx);
                        let z = i + nx * (j + ny * k);
                        let mut pruefen = |nb: usize| {
                            let w = wer[nb];
                            if w != u16::MAX && w != wer[z] {
                                let q = punkt_dreieck(self.ort(i, j, k), &tri[w as usize]);
                                if q < d[z] {
                                    d[z] = q;
                                    wer[z] = w;
                                }
                            }
                        };
                        if i0 > 0 { pruefen(if rx { z + 1 } else { z - 1 }); }
                        if j0 > 0 { pruefen(if ry { z + nx } else { z - nx }); }
                        if k0 > 0 { pruefen(if rz { z + nx * ny } else { z - nx * ny }); }
                    }
                }
            }
        }
        d.iter_mut().for_each(|x| *x = x.sqrt());
        (d, wer)
    }

    /// Macht Abstände im Inneren negativ (Strahlen entlang X, gerade/ungerade).
    pub fn vorzeichen(&self, netz: &Netz, d: &mut [f32]) {
        let [nx, ny, nz] = self.n;
        let mut treffer: Vec<Vec<f32>> = vec![Vec::new(); ny * nz];
        for t in &netz.d {
            let e = t.map(|i| self.lokal(netz.p[i as usize]));
            let g = |k: usize, n: usize| {
                let lo = e[0][k].min(e[1][k]).min(e[2][k]).ceil().max(0.0) as usize;
                let hi = e[0][k].max(e[1][k]).max(e[2][k]).floor().max(0.0) as usize;
                lo..(hi + 1).min(n)
            };
            for k in g(2, nz) {
                for j in g(1, ny) {
                    let q = [j as f64, k as f64];
                    // Jede Kante immer in derselben Richtung rechnen: Nachbardreiecke
                    // bekommen dann exakt entgegengesetzte Antworten
                    let seite = |a: usize, b: usize| {
                        let (u, v, s) = if t[a] < t[b] { (a, b, false) } else { (b, a, true) };
                        let w = (e[v][1] - e[u][1]) * (q[1] - e[u][2]) - (e[v][2] - e[u][2]) * (q[0] - e[u][1]);
                        ((w > 0.0) != s, if s { -w } else { w })
                    };
                    let (a, b, c) = (seite(1, 2), seite(2, 0), seite(0, 1));
                    if a.0 == b.0 && b.0 == c.0 {
                        let s = a.1 + b.1 + c.1;
                        if s != 0.0 {
                            treffer[j + ny * k].push(((a.1 * e[0][0] + b.1 * e[1][0] + c.1 * e[2][0]) / s) as f32);
                        }
                    }
                }
            }
        }
        for (zeile, tr) in treffer.iter_mut().enumerate() {
            tr.sort_unstable_by(f32::total_cmp);
            for paar in tr.chunks_exact(2) {
                for i in paar[0].ceil().max(0.0) as usize..((paar[1].floor() + 1.0).max(0.0) as usize).min(nx) {
                    d[i + nx * zeile] = -d[i + nx * zeile].abs();
                }
            }
        }
    }

    fn lokal(&self, p: V) -> [f64; 3] {
        [0, 1, 2].map(|k| (f64::from(p[k]) - f64::from(self.o[k])) / f64::from(self.h))
    }

    /// Dreilineare Zwischenwerte.
    pub fn lesen(&self, f: &[f32], p: V) -> f32 {
        let l = self.lokal(p);
        let g = [0, 1, 2].map(|k| (l[k].max(0.0) as usize).min(self.n[k] - 2));
        let t = [0, 1, 2].map(|k| ((l[k] - g[k] as f64) as f32).clamp(0.0, 1.0));
        let mut s = 0.0;
        for c in 0..8 {
            let b = [c & 1, c >> 1 & 1, c >> 2 & 1];
            let w: f32 = (0..3).map(|k| if b[k] == 1 { t[k] } else { 1.0 - t[k] }).product();
            s += w * f[g[0] + b[0] + self.n[0] * (g[1] + b[1] + self.n[1] * (g[2] + b[2]))];
        }
        s
    }

    /// Oberfläche dort, wo das Feld das Vorzeichen wechselt; innen ist negativ, Normalen zeigen nach außen.
    /// `scheibe(k, puffer)` füllt eine Lage des Feldes. Bricht ab, wenn es mehr als `grenze` Dreiecke werden.
    ///
    /// Mit `genau` werden scharfe Kanten nachgezogen: es bekommt eine Rasterkante (zwei
    /// Punktnummern und Orte) und liefert dazu den genauen Oberflächenpunkt.
    pub fn oberflaeche(&self, mut scheibe: impl FnMut(usize, &mut [f32]), grenze: usize, genau: Option<&dyn Genau>) -> Option<Netz> {
        let [nx, ny, nz] = self.n;
        let (faelle, ringe) = faelle();
        let mut stellen: Vec<Stelle> = Vec::new();
        // Dreiecke an Kantenpunkten: Randstrecke -> (Dreieck, Kantenpunkt)
        let mut faecher: HashMap<(u32, u32), Vec<(usize, u32)>> = HashMap::new();
        let mut netz = Netz::default();
        let (mut unten, mut oben) = (vec![1.0f32; nx * ny], vec![1.0f32; nx * ny]);
        const LEER: u32 = u32::MAX;
        // Punkte auf Kanten in X, Y (untere und obere Lage) und Z
        let mut ex = [vec![LEER; nx * ny], vec![LEER; nx * ny]];
        let mut ey = [vec![LEER; nx * ny], vec![LEER; nx * ny]];
        scheibe(0, &mut unten);
        for k in 0..nz - 1 {
            scheibe(k + 1, &mut oben);
            let mut ez = vec![LEER; nx * ny];
            for j in 0..ny - 1 {
                for i in 0..nx - 1 {
                    let z = i + nx * j;
                    let w = [unten[z], unten[z + 1], unten[z + nx], unten[z + nx + 1], oben[z], oben[z + 1], oben[z + nx], oben[z + nx + 1]];
                    let fall = (0..8).fold(0, |f, c| f | usize::from(w[c] < 0.0) << c);
                    let mut punkt = |netz: &mut Netz, stellen: &mut Vec<Stelle>, kante: u8| {
                        let (achse, c) = KANTEN[kante as usize];
                        let c = c as usize;
                        let q = z + (c & 1) + nx * (c >> 1 & 1);
                        let platz = match achse {
                            0 => &mut ex[c >> 2][q],
                            1 => &mut ey[c >> 2][q],
                            _ => &mut ez[q],
                        };
                        if *platz == LEER {
                            *platz = netz.p.len() as u32;
                            let (a, b) = (w[c], w[c | 1 << achse]);
                            let s = (a / (a - b)).clamp(0.01, 0.99);
                            let mut p = self.ort(i + (c & 1), j + (c >> 1 & 1), k + (c >> 2));
                            if let Some(genau) = genau {
                                let mut e = p;
                                e[achse as usize] += self.h;
                                let nr = q + nx * ny * (k + (c >> 2));
                                let st = genau.stelle((nr, nr + [1, nx, nx * ny][achse as usize]), (p, e), a < 0.0);
                                p = st.p;
                                stellen.push(st);
                            } else {
                                p[achse as usize] += s * self.h;
                            }
                            netz.p.push(p);
                        }
                        *platz
                    };
                    for (ring, tri) in ringe[fall].iter().zip(&faelle[fall]) {
                        if let Some(genau) = genau {
                            let r: Vec<u32> = ring.iter().map(|k| punkt(&mut netz, &mut stellen, *k)).collect();
                            if let Some(p) = kantenpunkt(&r, &stellen, self.ort(i, j, k), self.h, &|p| genau.hinein(z + nx * ny * k, p)) {
                                let f = netz.p.len() as u32;
                                netz.p.push(p);
                                stellen.push(Stelle { p, n: [0.0; 3], teil: false });
                                for m in 0..r.len() {
                                    let (u, v) = (r[m], r[(m + 1) % r.len()]);
                                    faecher.entry((u.min(v), u.max(v))).or_default().push((netz.d.len(), f));
                                    netz.d.push([f, u, v]);
                                }
                                continue;
                            }
                        }
                        for t in tri {
                            let e = t.map(|k| punkt(&mut netz, &mut stellen, k));
                            netz.d.push(e);
                        }
                    }
                }
            }
            if netz.d.len() > grenze {
                return None;
            }
            std::mem::swap(&mut unten, &mut oben);
            ex.swap(0, 1);
            ey.swap(0, 1);
            ex[1].fill(LEER);
            ey[1].fill(LEER);
        }
        // Kantenpunkte benachbarter Würfel verbinden: so entsteht die scharfe Kante
        let mut paare = std::collections::HashSet::new();
        let mut strecken: Vec<_> = faecher.into_iter().filter(|(_, f)| f.len() == 2).collect();
        strecken.sort_unstable_by_key(|x| x.0);
        for (_, f) in strecken {
            let ((d1, f1), (d2, f2)) = (f[0], f[1]);
            let [_, u, v] = netz.d[d1];
            let normale = |t: [u32; 3]| {
                let [a, b, c] = t.map(|i| netz.p[i as usize]);
                let n = kreuz(sub(b, a), sub(c, a));
                let l = dot(n, n).sqrt();
                n.map(|x| x / l.max(1e-20))
            };
            let (a, b) = ([f1, u, f2], [f1, f2, v]);
            let passt = dot(normale(a), stellen[u as usize].n) > 0.3 && dot(normale(b), stellen[v as usize].n) > 0.3;
            if passt && paare.insert((f1.min(f2), f1.max(f2))) {
                netz.d[d1] = a;
                netz.d[d2] = b;
            }
        }
        Some(netz)
    }
}

/// Genauer Oberflächenpunkt mit Normale; `teil` = liegt auf der Bauteiloberfläche (nicht am Gitter).
#[derive(Clone, Copy)]
pub struct Stelle {
    pub p: V,
    pub n: V,
    pub teil: bool,
}

pub trait Genau {
    /// Übergang auf der Rasterkante zwischen zwei Punkten (Nummern, Orte, erster ist Material).
    fn stelle(&self, nr: (usize, usize), ort: (V, V), a_drin: bool) -> Stelle;
    /// Schiebt einen Punkt im Würfel ab Rasterpunkt `nr` auf das Bauteil zurück, falls er knapp
    /// daneben liegt (runde Kanten). `None`, wenn das nicht gelingt.
    fn hinein(&self, nr: usize, p: V) -> Option<V>;
}

/// Läuft durch diesen Würfel eine scharfe Kante des Bauteils? Dann der Punkt, an dem sich
/// die beteiligten Flächen treffen.
fn kantenpunkt(ring: &[u32], stellen: &[Stelle], ecke: V, h: f32, hinein: &dyn Fn(V) -> Option<V>) -> Option<V> {
    let s = || ring.iter().map(|i| &stellen[*i as usize]);
    let scharf = s().any(|a| a.teil && s().any(|b| dot(a.n, b.n) < 0.85));
    if !scharf {
        return None;
    }
    let z = ring.len() as f32;
    let m = [0, 1, 2].map(|k| s().map(|a| a.p[k]).sum::<f32>() / z);
    // Kleinste Quadrate: möglichst auf allen Tangentialebenen, ohne Vorgabe nahe der Mitte.
    // Die Flächen des Bauteils sind genau und zählen weit mehr als die krummen Gitterwände.
    let (mut a, mut b) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for q in s() {
        let g = if q.teil { 1000.0 } else { 1.0 };
        let (n, d) = (q.n.map(f64::from), f64::from(dot(q.n, sub(q.p, m))));
        for i in 0..3 {
            b[i] += g * n[i] * d;
            for j in 0..3 {
                a[i][j] += g * n[i] * n[j];
            }
        }
    }
    let det = |c: [[f64; 3]; 3]| {
        c[0][0] * (c[1][1] * c[2][2] - c[1][2] * c[2][1]) - c[0][1] * (c[1][0] * c[2][2] - c[1][2] * c[2][0])
            + c[0][2] * (c[1][0] * c[2][1] - c[1][1] * c[2][0])
    };
    // Der Punkt muss in seinem Würfel bleiben; sonst stärker zur Mitte ziehen
    [0.03, 0.3, 3.0].into_iter().find_map(|zug| {
        let mut a = a;
        (0..3).for_each(|i| a[i][i] += zug);
        let d = det(a);
        let p = [0, 1, 2].map(|k| {
            let mut c = a;
            c[k] = b;
            m[k] + (det(c) / d) as f32
        });
        let im_wuerfel = (0..3).all(|k| p[k] > ecke[k] - 0.15 * h && p[k] < ecke[k] + 1.15 * h);
        if im_wuerfel { hinein(p) } else { None }
    })
}

/// Würfelkanten: (Achse, Ecke am Anfang). Ecke = Bits x, y, z.
const KANTEN: [(u8, u8); 12] = [
    (0, 0), (0, 2), (0, 4), (0, 6),
    (1, 0), (1, 1), (1, 4), (1, 5),
    (2, 0), (2, 1), (2, 2), (2, 3),
];

/// Baut die 256 Fälle selbst auf: auf jeder Würfelseite werden innere Ecken einzeln
/// abgetrennt. Zwei Nachbarwürfel teilen sich so immer dieselben Randstrecken.
fn faelle() -> (Vec<Vec<Vec<[u8; 3]>>>, Vec<Vec<Vec<u8>>>) {
    let kante = |a: usize, b: usize| {
        KANTEN.iter().position(|(ax, c)| *c as usize == a.min(b) && a.min(b) | 1 << ax == a.max(b)).unwrap()
    };
    // Ecken jeder Seite, von außen gesehen gegen den Uhrzeigersinn
    let mut seiten = Vec::new();
    for ax in 0..3 {
        let (u, v) = (1 << ((ax + 1) % 3), 1 << ((ax + 2) % 3));
        seiten.push([0, v, u | v, u]);
        seiten.push([0, u, u | v, v].map(|c| c | 1 << ax));
    }
    let gleiche_seite = |a: usize, b: usize| {
        seiten.iter().any(|s| {
            let auf = |k: usize| (0..4).any(|i| kante(s[i], s[(i + 1) % 4]) == k);
            auf(a) && auf(b)
        })
    };
    (0..256usize).map(|fall| {
        let drin = |c: usize| fall >> c & 1 == 1;
        let mut weiter = [usize::MAX; 12];
        for s in &seiten {
            for i in 0..4 {
                if drin(s[i]) && !drin(s[(i + 1) % 4]) {
                    // rückwärts bis zum Anfang des inneren Stücks
                    let mut a = i;
                    while drin(s[(a + 3) % 4]) {
                        a = (a + 3) % 4;
                    }
                    weiter[kante(s[(a + 3) % 4], s[a])] = kante(s[i], s[(i + 1) % 4]);
                }
            }
        }
        let (mut dreiecke, mut ringe) = (Vec::new(), Vec::new());
        let mut offen: Vec<bool> = weiter.iter().map(|w| *w != usize::MAX).collect();
        for start in 0..12 {
            if !offen[start] {
                continue;
            }
            let mut ring = Vec::new();
            let mut k = start;
            while offen[k] {
                offen[k] = false;
                ring.push(k);
                k = weiter[k];
            }
            dreiecke.push(zerlegen(&ring, &gleiche_seite));
            ringe.push(ring.iter().map(|k| *k as u8).collect());
        }
        (dreiecke, ringe)
    }).unzip()
}

/// Zerlegt einen Ring in Dreiecke, möglichst ohne Diagonalen auf einer Würfelseite
/// (die könnten mit dem Nachbarwürfel eine vierfache Kante ergeben).
fn zerlegen(ring: &[usize], gleich: &impl Fn(usize, usize) -> bool) -> Vec<[u8; 3]> {
    fn suche(r: &[usize], gleich: &impl Fn(usize, usize) -> bool, streng: bool) -> Option<Vec<[u8; 3]>> {
        if r.len() == 3 {
            return Some(vec![[r[0] as u8, r[1] as u8, r[2] as u8]]);
        }
        for i in 0..r.len() {
            let (a, b, c) = (r[i], r[(i + 1) % r.len()], r[(i + 2) % r.len()]);
            if streng && gleich(a, c) {
                continue;
            }
            let mut rest = r.to_vec();
            rest.remove((i + 1) % r.len());
            if let Some(mut t) = suche(&rest, gleich, streng) {
                t.push([a as u8, b as u8, c as u8]);
                return Some(t);
            }
        }
        None
    }
    suche(ring, gleich, true).or_else(|| suche(ring, gleich, false)).unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn quader(a: V, b: V) -> Netz {
        let p = (0..8).map(|c| [0, 1, 2].map(|k| if c >> k & 1 == 1 { b[k] } else { a[k] })).collect();
        let d = vec![
            [0, 2, 3], [0, 3, 1], [4, 5, 7], [4, 7, 6], [0, 1, 5], [0, 5, 4],
            [2, 6, 7], [2, 7, 3], [0, 4, 6], [0, 6, 2], [1, 3, 7], [1, 7, 5],
        ];
        Netz { p, d }
    }

    #[test]
    fn abstandsfeld_eines_quaders() {
        let n = quader([0.0; 3], [20.0, 12.0, 8.0]);
        assert!((n.volumen() - 1920.0).abs() < 0.01 && n.geschlossen());
        let r = Raster::um(n.kasten(), 0.5);
        let tri: Vec<_> = (0..n.d.len()).map(|i| n.ecken(i)).collect();
        let mut d = r.abstand(&tri).0;
        r.vorzeichen(&n, &mut d);
        for k in 0..r.n[2] {
            for j in 0..r.n[1] {
                for i in 0..r.n[0] {
                    let p = r.ort(i, j, k);
                    let q = [(p[0] - 10.0).abs() - 10.0, (p[1] - 6.0).abs() - 6.0, (p[2] - 4.0).abs() - 4.0];
                    let a = q.map(|x| x.max(0.0));
                    let soll = dot(a, a).sqrt() + q[0].max(q[1]).max(q[2]).min(0.0);
                    let ist = d[i + r.n[0] * (j + r.n[1] * k)];
                    assert!((soll - ist).abs() < 2e-3, "{p:?} {soll} {ist}");
                }
            }
        }
    }

    #[test]
    fn gltf_bleibt_unter_der_grenze() {
        let p: Vec<V> = (0..300_000).map(|i| [i as f32, 0.0, 1.0]).collect();
        let d = (0..299_998).map(|i| [i, i + 1, i + 2]).collect();
        let (kopf, dateien) = Netz { p, d }.gltf("x", "y");
        assert!(dateien.len() > 3 && dateien.iter().all(|x| x.len() < 1 << 20));
        let ecken: u64 = kopf["accessors"].as_array().unwrap().iter().skip(1).step_by(2).map(|a| a["count"].as_u64().unwrap()).sum();
        assert_eq!(ecken, 3 * 299_998);
    }

    #[test]
    fn kugel_aus_feld() {
        let r = Raster::um(([-10.0; 3], [10.0; 3]), 0.5);
        let n = r.oberflaeche(|k, s| {
            for (z, w) in s.iter_mut().enumerate() {
                let p = r.ort(z % r.n[0], z / r.n[0], k);
                *w = dot(p, p).sqrt() - 10.0;
            }
        }, usize::MAX, None).unwrap();
        assert!(n.geschlossen());
        let soll = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
        assert!((n.volumen() / soll - 1.0).abs() < 0.005, "{} {soll}", n.volumen());
    }

    /// Rauschen trifft alle 256 Fälle samt mehrdeutiger Seiten: das Netz muss trotzdem dicht sein.
    #[test]
    fn rauschen_ist_dicht() {
        let r = Raster { o: [0.0; 3], h: 1.0, n: [40; 3] };
        let mut s = 7u32;
        let n = r.oberflaeche(|k, b| {
            for (z, w) in b.iter_mut().enumerate() {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let (i, j) = (z % 40, z / 40);
                let rand = i == 0 || j == 0 || k == 0 || i == 39 || j == 39 || k == 39;
                *w = if rand { 1.0 } else { (s >> 8) as f32 / 8_388_608.0 - 1.0 + 1e-6 };
            }
        }, usize::MAX, None).unwrap();
        assert!(n.d.len() > 50_000);
        assert!(n.geschlossen());
    }
}
