//! Formwerk – SolidCraft-Plugin für Leichtbau: Gitter mit fester Außenhaut und
//! generatives Design (MIT).
//!
//! Das Ergebnis entsteht als Netz und geht als glTF über den freigegebenen Ordner
//! „ablage“ in den Entwurf. Die Vorschau darf keine Dateien schreiben; sie schneidet das
//! Bauteil stattdessen auf und zeigt das Gitter auf der Schnittfläche.

/// Text in der Sprache dieses Pakets: deutsch, mit dem Feature `englisch` englisch.
macro_rules! tx {
    ($de:literal, $en:literal $($rest:tt)*) => {
        if cfg!(feature = "englisch") { format!($en $($rest)*) } else { format!($de $($rest)*) }
    };
}

mod bau;
mod druck;
mod farbe;
mod fachwerk;
mod fem;
mod form;
mod gitter;
mod kern;
mod verbinden;

wit_bindgen::generate!({ path: "wit", world: "formwerk" });

use bau::{Auftrag, Haut, Verlauf};
use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::{commands, control, files, forms, user_storage};
use exports::craft::plugin::entry::Guest;
use form::{Formauftrag, Last};
use gitter::{Art, Gitter, V};
use kern::Netz;
use verbinden::{Lager, Menge, Zylinder};
use serde_json::{Value, json};
use std::fmt::Write;

struct Plugin;

/// Name des freigegebenen Ordners, wie er bei der Installation zu lesen ist
const ABLAGE: &str = if cfg!(feature = "englisch") { "exchange" } else { "ablage" };

fn run(befehl: &str, args: Value) -> Result<Value, PluginError> {
    let antwort = commands::run(befehl, &args.to_string())?;
    Ok(serde_json::from_str(&antwort).unwrap_or(Value::Null))
}

fn fehler(feld: &str, grund: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: feld.into(), reason: grund.to_string() })
}

fn v3(v: &Value) -> Option<V> {
    Some([v[0].as_f64()? as f32, v[1].as_f64()? as f32, v[2].as_f64()? as f32])
}

/// Für jeden Punkt: (Abstand zum Körper, Name der nächsten Fläche)
fn naechste_flaechen(koerper: &str, pts: &[V]) -> Result<Vec<(f64, String)>, PluginError> {
    let mut out = Vec::with_capacity(pts.len());
    for teil in pts.chunks(256) {
        let r = run("inspect.distance_to_body", json!({"body": koerper, "points": teil}))?;
        for x in r["results"].as_array().into_iter().flatten() {
            out.push((x["distance_mm"].as_f64().unwrap_or(f64::MAX), x["face"].as_str().unwrap_or("").to_string()));
        }
    }
    Ok(out)
}

fn netz_lesen(koerper: &str) -> Result<Netz, PluginError> { netz_lesen_grob(koerper, "koerper", &[0.02, 0.05, 0.12, 0.3]) }

/// Nimmt die erste Toleranz, mit der ein geschlossenes Netz herauskommt, das nicht zu groß ist.
fn netz_lesen_grob(koerper: &str, feld: &str, toleranzen: &[f64]) -> Result<Netz, PluginError> {
    let mut letzter = None;
    for tol in toleranzen {
        match run("model.mesh", json!({"body": koerper, "tolerance": tol})) {
            Ok(m) => {
                let p: Option<Vec<V>> = m["positions"].as_array().into_iter().flatten().map(v3).collect();
                let d: Option<Vec<[u32; 3]>> = m["triangles"].as_array().into_iter().flatten()
                    .map(|t| Some([t[0].as_u64()? as u32, t[1].as_u64()? as u32, t[2].as_u64()? as u32]))
                    .collect();
                if let (Some(p), Some(d)) = (p, d) {
                    let mut n = Netz { p, d };
                    if n.volumen() < 0.0 {
                        n.umdrehen();
                    }
                    if n.geschlossen() && n.d.len() < usize::from(u16::MAX) {
                        return Ok(n);
                    }
                }
            }
            Err(e) => letzter = Some(e),
        }
    }
    Err(letzter.unwrap_or_else(|| fehler(feld, tx!("Die Oberfläche dieses Körpers ist nicht geschlossen. Bitte einen Volumenkörper wählen.", "The surface of this body is not closed. Please pick a solid body."))))
}

/// Die Dreiecke der angeklickten Flächen, sortiert.
fn flaechen(p: &Value, feld: &str, koerper: &str, netz: &Netz, liste: &Value) -> Result<Vec<usize>, PluginError> {
    let mut aus = Vec::new();
    let mut namen: Option<Vec<(f64, String)>> = None;
    for w in p[feld].as_array().into_iter().flatten() {
        if w["body"].as_str() != Some(koerper) {
            return Err(fehler(feld, tx!("Diese Fläche gehört nicht zum gewählten Körper „{koerper}“.", "This face does not belong to the picked body “{koerper}”.")));
        }
        let info = liste["faces"].as_array().into_iter().flatten().find(|f| f["index"] == w["index"])
            .ok_or_else(|| fehler(feld, tx!("Die gewählte Fläche gibt es nicht mehr. Bitte neu wählen.", "The picked face no longer exists. Please pick it again.")))?;
        let soll = info["area"].as_f64().unwrap_or(0.0);
        let ort = v3(&info["point"]).unwrap_or([0.0; 3]);
        // Erst bis zu den Knickkanten suchen; passt der Inhalt nicht, jedes Dreieck zuordnen lassen
        let gefunden = [0.9999, 0.9].iter().map(|k| netz.zusammenhang(ort, *k))
            .find(|t| (netz.inhalt(t) / soll.max(1e-9) - 1.0).abs() < 0.01);
        match gefunden {
            Some(t) => aus.extend(t),
            None => {
                if namen.is_none() {
                    let mitten: Vec<V> = (0..netz.d.len()).map(|i| netz.mitte(i)).collect();
                    namen = Some(naechste_flaechen(koerper, &mitten)?);
                }
                let name = info["name"].as_str().unwrap_or("");
                aus.extend(namen.iter().flatten().enumerate().filter(|(_, x)| x.1 == name).map(|(i, _)| i));
            }
        }
    }
    aus.sort_unstable();
    aus.dedup();
    Ok(aus)
}

fn vorschau(a: &Auftrag, netz: &Netz, koerper: &str) -> Result<(), PluginError> {
    let (lo, hi) = netz.kasten();
    let m = [0, 1, 2].map(|k| hi[k] - lo[k]);
    // Quer zur dünnsten Richtung schneiden, da ist am meisten zu sehen
    let achse = (0..3).min_by(|a, b| m[*a].total_cmp(&m[*b])).unwrap_or(2);
    let hoehe = 0.5 * (lo[achse] + hi[achse]) + 0.013;
    let ringe = a.schnitt(netz, achse, hoehe);
    if ringe.is_empty() {
        return Err(fehler("zelle", tx!("Im Schnitt bleibt kein Material übrig. Kleinere Zelle oder dickere Wände wählen.", "No material is left in the section. Use a smaller cell or thicker walls.")));
    }
    // Weggeschnitten wird die Seite zum Betrachter: oben, rechts oder vorn
    let vorn = achse == 1;
    let mut ecke = lo.map(|x| x - 1.0);
    let mut mass = m.map(|x| x + 2.0);
    mass[achse] = m[achse] / 2.0 + 1.0;
    if !vorn {
        ecke[achse] = hoehe;
    } else {
        ecke[achse] = hoehe - mass[achse];
    }
    run("solid.box", json!({
        "corner": ecke, "length": mass[0], "width": mass[1], "height": mass[2], "operation": "cut", "targets": [koerper]
    }))?;
    let mut dxf = String::from("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for r in &ringe {
        let _ = write!(dxf, "0\nLWPOLYLINE\n8\n0\n90\n{}\n70\n1\n", r.len());
        for q in r {
            let _ = write!(dxf, "10\n{:.4}\n20\n{:.4}\n", q[0], q[1]);
        }
    }
    dxf.push_str("0\nENDSEC\n0\nEOF\n");
    let achsen = |k: usize| [0, 1, 2].map(|i| if i == k { 1.0 } else { 0.0 });
    let mut o = [0.0; 3];
    o[achse] = hoehe;
    let neu = run("sketch.create", json!({
        "plane": {"origin": o, "x_dir": achsen((achse + 1) % 3), "y_dir": achsen((achse + 2) % 3)}
    }))?;
    run("sketch.insert_dxf", json!({"text": dxf}))?;
    run("sketch.finish", json!({}))?;
    run("solid.extrude", json!({
        "sketch": neu["sketch"], "operation": "new", "direction": if vorn { "negative" } else { "positive" },
        "distance": 0.4, "touching": "one_body"
    }))?;
    Ok(())
}

/// Der gewählte Körper: Name und Oberfläche.
fn teil_lesen(p: &Value) -> Result<(String, Netz), PluginError> {
    let wahl = &p["koerper"][0];
    let Some(koerper) = wahl["body"].as_str().or(wahl["name"].as_str()).filter(|_| wahl["type"] == "body") else {
        return Err(fehler("koerper", tx!("Bitte einen Körper wählen.", "Please pick a body.")));
    };
    control::progress(0.02, &tx!("Bauteil lesen", "Reading the part"));
    let teil = netz_lesen(koerper)?;
    lage_pruefen(koerper, &teil, "koerper", 0.01)?;
    Ok((koerper.to_string(), teil))
}

/// Das Netz steht in Koordinaten der Komponente; verschobene Komponenten erkennen
fn lage_pruefen(koerper: &str, teil: &Netz, feld: &str, genau: f64) -> Result<(), PluginError> {
    let probe: Vec<V> = teil.p.iter().step_by(teil.p.len() / 40 + 1).copied().collect();
    if naechste_flaechen(koerper, &probe)?.iter().any(|x| x.0.abs() > genau) {
        return Err(fehler(feld, tx!("Der Körper liegt in einer verschobenen Komponente. Das geht nur in der unverschobenen Lage.", "The body is in a moved component. This only works in its original position.")));
    }
    Ok(())
}

/// Legt das Ergebnis im Ordner ab und öffnet den Dialog zum Einfügen.
fn ablegen(p: &Value, netz: &Netz, belastung: Option<&farbe::Belastung>, name: &str, titel: &str, koerper: &str, ausblenden: bool) -> Result<(), PluginError> {
    control::progress(0.96, &tx!("Ergebnis ablegen", "Saving the result"));
    // Immer dieselben Dateinamen: der Entwurf behält das Netz selbst, der Ordner läuft nicht voll
    let (kopf, dateien) = netz.gltf(name, "formwerk");
    for (i, d) in dateien.iter().enumerate() {
        files::write_file(ABLAGE, &format!("formwerk-{}.bin", i + 1), d)?;
    }
    files::write_file(ABLAGE, "formwerk.gltf", kopf.to_string().as_bytes())?;
    // Belastung in Farbe als zweites Teil. Der Titel merkt sich, dass die Datei zu dieser Form gehört
    let mut bunt = Value::Null;
    if let Some(b) = belastung.filter(|_| p["farben"] == true) {
        control::progress(0.98, &tx!("Belastung einfärben", "Colouring the stress"));
        let (kopf, dateien, rot) = farbe::dateien(b, netz, "farbe");
        for (i, d) in dateien.iter().enumerate() {
            files::write_file(ABLAGE, &format!("farbe-{}.bin", i + 1), d)?;
        }
        files::write_file(ABLAGE, "farbe.gltf", kopf.to_string().as_bytes())?;
        bunt = json!(tx!("Belastung (Rot ab {} MPa, Werkstoff hält {:.0} MPa)", "Stress (red from {} MPa, material holds {:.0} MPa)", farbe::zahl(rot), stoff_aus(p).2));
    }
    user_storage::set("farben", &bunt.to_string())?;
    user_storage::set("original", &json!(koerper).to_string())?;
    // SolidCraft legt die Dateien erst nach diesem Lauf in den Ordner. Darum fügt ein zweiter,
    // schon ausgefüllter Dialog sie ein. Skripte schalten „danach_einfuegen“ aus und rufen „einfuegen“ selbst auf
    // (dort gibt es keine Fenster, und die Anfrage würde den Lauf abbrechen).
    if p["danach_einfuegen"] != false {
        forms::open("einfuegen", &json!({
            "name": titel, "original": koerper, "ausblenden": ausblenden, "volumenkoerper": false, "farben": !bunt.is_null()
        }).to_string())?;
    }
    Ok(())
}

/// Werkstoffe: Name, E-Modul (MPa), Festigkeit (MPa, gedruckt eher vorsichtig), Dichte (g/cm³)
const STOFFE: [(&str, f32, f32, f32); 7] = [
    ("pla", 2800.0, 40.0, 1.24), ("petg", 1900.0, 35.0, 1.27), ("abs", 1900.0, 30.0, 1.05), ("nylon", 1400.0, 35.0, 1.13),
    ("alu", 70_000.0, 200.0, 2.7), ("stahl", 210_000.0, 235.0, 7.85), ("titan", 114_000.0, 830.0, 4.43),
];

fn stoff_aus(p: &Value) -> &'static (&'static str, f32, f32, f32) {
    STOFFE.iter().find(|s| Some(s.0) == p["werkstoff"].as_str()).unwrap_or(&STOFFE[0])
}

/// „gibt 0,3 mm nach, Reserve 4,5-fach“
fn zustand(weg: f32, reserve: f32) -> String {
    let komma = |x: f32| if cfg!(feature = "englisch") { x.to_string() } else { x.to_string().replace('.', ",") };
    let rund = |x: f32, n: f32| (x * n).round() / n;
    tx!("gibt {} mm nach, Reserve {}-fach", "gives {} mm, reserve {}x", komma(rund(weg, 100.0)),
        if reserve > 99.0 { tx!("über 99", "over 99") } else { komma(rund(reserve, 10.0)) })
}

fn formen(p: &Value) -> Result<String, PluginError> {
    let zahl = |n: &str, sonst: f32| p[n].as_f64().map_or(sonst, |x| x as f32);
    let (koerper, teil) = teil_lesen(p)?;
    let liste = run("model.faces", json!({"body": koerper}))?;
    let wahl = |feld: &str| flaechen(p, feld, &koerper, &teil, &liste);
    let fest = wahl("fest")?;
    if fest.is_empty() {
        return Err(fehler("fest", tx!("Bitte anklicken, wo das Teil befestigt ist, zum Beispiel die Schraubenlöcher.", "Please pick where the part is fixed, for example the screw holes.")));
    }
    let anzahl = p["lastfaelle"].as_str().and_then(|x| x.parse().ok()).unwrap_or(1usize);
    let mut lasten = Vec::new();
    for i in 1..=anzahl.clamp(1, 4) {
        let f = |n: &str| if i == 1 { n.to_string() } else { format!("{n}_{i}") };
        // Ohne eigene Flächen greift die Kraft an denselben an wie die erste
        let mut an = wahl(&f("last"))?;
        if an.is_empty() && i > 1 {
            an = wahl("last")?;
        }
        if an.is_empty() {
            return Err(fehler("last", tx!("Bitte anklicken, wo die Kraft angreift.", "Please pick where the force acts.")));
        }
        if an.iter().any(|d| fest.binary_search(d).is_ok()) {
            return Err(fehler(&f("last"), tx!("Eine dieser Flächen ist schon als Befestigung gewählt. Dort kann keine Kraft wirken.", "One of these faces is already picked as fixed. No force can act there.")));
        }
        let kraft = ["x", "y", "z"].map(|a| zahl(&f(&format!("kraft_{a}")), 0.0));
        if kraft == [0.0; 3] {
            return Err(fehler(&f("kraft_z"), tx!("Diese Kraft ist null. Mindestens eine Richtung ausfüllen.", "This force is zero. Fill in at least one direction.")));
        }
        lasten.push(Last { flaechen: an, kraft });
    }
    let stoff = stoff_aus(p);
    let (elemente, runden) = match p["genauigkeit"].as_str() { Some("grob") => (18_000, 30), Some("fein") => (130_000, 50), _ => (50_000, 42) };
    let druck = match p["druck"].as_str() {
        Some("links") => Some((0, false)), Some("rechts") => Some((0, true)),
        Some("vorn") => Some((1, false)), Some("hinten") => Some((1, true)),
        Some("unten") => Some((2, false)), Some("oben") => Some((2, true)),
        _ => None,
    };
    if let Some((a, _)) = druck && p[["gleich_x", "gleich_y", "gleich_z"][a]] == true {
        return Err(fehler("druck", tx!("Entlang der Druckrichtung kann das Teil nicht spiegelgleich sein: unten braucht es andere Formen als oben. Den Haken bei „gleich“ für diese Richtung wegnehmen.", "The part cannot be mirrored along the print direction: the bottom needs other shapes than the top. Untick “Same” for this direction.")));
    }
    // „Überall gleich dick“: entlang der dünnsten Seite des Bauraums
    let durch = (p["flach"] == true).then(|| {
        let (lo, hi) = teil.kasten();
        (0..3).min_by(|a, b| (hi[*a] - lo[*a]).total_cmp(&(hi[*b] - lo[*b]))).unwrap_or(2)
    });
    // Flach liegend hat so eine Platte keine Überhänge
    let druck = druck.filter(|d| Some(d.0) != durch);
    let a = Formauftrag {
        fest, lasten, halten: wahl("halten")?, rand: zahl("rand", 4.0), anteil: zahl("material", 30.0) / 100.0,
        dicke: zahl("mindestdicke", 6.0), gleich: ["gleich_x", "gleich_y", "gleich_z"].map(|n| p[n] == true), durch, druck,
        elemente, runden, e_modul: stoff.1, leer: (form::LEER, form::LEER), zuviel: 0.0, filter: 0.7, exponent: (1.5, 3.0), schritte: 60, scharf: 8.0, rest: (1e-2, 4e-3),
    };
    let f = a.bauen(&teil, |t, was| control::progress(t, was)).map_err(|e| fehler("material", e))?;
    let anteil = 100.0 * f.netz.volumen() / teil.volumen();
    let weg = f.werte.iter().map(|w| w.0).fold(0.0, f32::max);
    let druck = f.werte.iter().map(|w| w.1).fold(0.0, f32::max);
    let reserve = stoff.2 / druck.max(1e-6);
    let mut stand = zustand(weg, reserve);
    if f.gerissen {
        stand = tx!("Streben abgerissen: mehr Material oder kleinere Mindestdicke wählen; {stand}", "struts broken off: use more material or a smaller minimum thickness; {stand}");
    }
    // Für „Letzte Form ändern“
    user_storage::set("form", &p.to_string())?;
    user_storage::set("werkzeug", "\"form\"")?;
    ablegen(p, &f.netz, Some(&f.belastung), &tx!("Form {koerper}", "Shape {koerper}"),
        &tx!("Form {koerper} ({anteil:.0} % Material, {stand})", "Shape {koerper} ({anteil:.0} % material, {stand})"), &koerper, true)?;
    Ok(json!({
        "material_prozent": (anteil * 10.0).round() / 10.0,
        "verformung_mm": f.werte.iter().map(|w| w.0).collect::<Vec<_>>(),
        "verformung_voll_mm": f.voll,
        "spannung_mpa": f.werte.iter().map(|w| w.1).collect::<Vec<_>>(),
        "reserve": reserve, "streben_abgerissen": f.gerissen,
        "wuerfel_mm": f.schritt, "dreiecke": f.netz.d.len(), "lose_teile": f.lose, "cg": f.cg
    }).to_string())
}

fn name_von(wahl: &Value) -> Option<&str> { wahl["body"].as_str().or(wahl["name"].as_str()) }

/// Ein angeklicktes Lager: rund, wenn der ganze Körper ein Bolzen ist.
fn lager_lesen(name: &str, feld: &str) -> Result<Lager, PluginError> {
    let netz = netz_lesen_grob(name, feld, &[0.02, 0.05, 0.12, 0.3])?;
    lage_pruefen(name, &netz, feld, 0.01)?;
    let liste = run("model.faces", json!({"body": name}))?;
    let runde: Vec<(V, V, f32)> = liste["faces"].as_array().into_iter().flatten()
        .filter_map(|f| { let z = &f["cylinder"]; Some((v3(&z["axis"])?, v3(&z["origin"])?, z["radius"].as_f64()? as f32)) }).collect();
    let rund = Zylinder::erkennen(&netz, &runde);
    Ok(Lager { name: name.to_string(), netz, rund, flaeche: None })
}

/// Eine angeklickte Fläche als Anschluss. `bekannt` spart das Lesen, wenn der Körper schon da ist.
fn flaeche_lesen(wahl: &Value, name: &str, feld: &str, bekannt: Option<Netz>) -> Result<Lager, PluginError> {
    let netz = match bekannt {
        Some(n) => n,
        None => { let n = netz_lesen_grob(name, feld, &[0.02, 0.05, 0.12, 0.3])?; lage_pruefen(name, &n, feld, 0.01)?; n }
    };
    let liste = run("model.faces", json!({"body": name}))?;
    let t = flaechen(&json!({feld: [wahl]}), feld, name, &netz, &liste)?;
    if t.is_empty() {
        return Err(fehler(feld, tx!("Die gewählte Fläche gibt es nicht mehr. Bitte neu wählen.", "The picked face no longer exists. Please pick it again.")));
    }
    let flaeche = Some(verbinden::Flaeche::neu(&netz, &t));
    Ok(Lager { name: name.to_string(), netz, rund: None, flaeche })
}

/// Lager verbinden: generatives Design ohne gezeichneten Bauraum.
fn verbinden_eintrag(p: &Value) -> Result<String, PluginError> {
    let zahl = |n: &str, sonst: f32| p[n].as_f64().map_or(sonst, |x| x as f32);
    control::progress(0.01, &tx!("Lager lesen", "Reading the bearings"));
    let mut lager: Vec<Lager> = Vec::new();
    // Je Anschluss die Nummer der Fläche, bei ganzen Körpern nichts
    let mut nummern: Vec<Option<String>> = Vec::new();
    let mut waehlen = |feld: &str| -> Result<Vec<usize>, PluginError> {
        let mut aus = Vec::new();
        let flaechenfeld = feld.replacen("fest", "fest_flaechen", 1).replacen("last", "last_flaechen", 1);
        for w in p[&flaechenfeld].as_array().into_iter().flatten() {
            let Some(name) = name_von(w) else { continue };
            let nummer = Some(w["index"].to_string());
            let i = match (0..lager.len()).find(|i| lager[*i].name == name && nummern[*i] == nummer) {
                Some(i) => i,
                None => {
                    let bekannt = lager.iter().find(|l| l.name == name).map(|l| l.netz.clone());
                    lager.push(flaeche_lesen(w, name, &flaechenfeld, bekannt)?);
                    nummern.push(nummer);
                    lager.len() - 1
                }
            };
            if !aus.contains(&i) { aus.push(i) }
        }
        for name in p[feld].as_array().into_iter().flatten().filter_map(name_von) {
            let i = match (0..lager.len()).find(|i| lager[*i].name == name && nummern[*i].is_none()) {
                Some(i) => i,
                None => {
                    if lager.iter().any(|l| l.name == name) {
                        return Err(fehler(feld, tx!("Von „{name}“ ist schon eine Fläche gewählt. Bitte entweder den Körper oder seine Flächen nehmen.", "A face of “{name}” is already picked. Please use either the body or its faces.")));
                    }
                    lager.push(lager_lesen(name, feld)?);
                    nummern.push(None);
                    lager.len() - 1
                }
            };
            if !aus.contains(&i) {
                aus.push(i);
            }
        }
        Ok(aus)
    };
    let fest = waehlen("fest")?;
    if fest.is_empty() {
        if p["anschluss"] == "flaechen" {
            return Err(fehler("fest_flaechen", tx!("Bitte die Flächen anklicken, die festsitzen.", "Please pick the faces that are held in place.")));
        }
        return Err(fehler("fest", tx!("Bitte die Lager anklicken, die festsitzen, bei einer Schwinge zum Beispiel die am Rahmen.", "Please pick the bearings that are held in place, for a swingarm the ones on the frame.")));
    }
    let mut lasten = Vec::new();
    for i in 1..=p["lastfaelle"].as_str().and_then(|x| x.parse().ok()).unwrap_or(1usize).clamp(1, 4) {
        let f = |n: &str| if i == 1 { n.to_string() } else { format!("{n}_{i}") };
        let mut an = waehlen(&f("last"))?;
        if an.is_empty() && i > 1 {
            an = waehlen("last")?;
        }
        if an.is_empty() {
            if p["anschluss"] == "flaechen" {
                return Err(fehler("last_flaechen", tx!("Bitte die Fläche anklicken, an der die Kraft zieht.", "Please pick the face the force acts on.")));
            }
            return Err(fehler("last", tx!("Bitte das Lager anklicken, an dem die Kraft zieht, bei einer Schwinge das am Rad.", "Please pick the bearing the force acts on, for a swingarm the one on the wheel.")));
        }
        if an.iter().any(|x| fest.contains(x)) {
            if an.iter().any(|x| fest.contains(x) && lager[*x].flaeche.is_some()) {
                return Err(fehler(&f("last_flaechen"), tx!("Diese Fläche ist schon als fest gewählt. Dort kann keine Kraft wirken.", "This face is already picked as fixed. No force can act there.")));
            }
            return Err(fehler(&f("last"), tx!("Dieses Lager ist schon als fest gewählt. Dort kann keine Kraft wirken.", "This bearing is already picked as fixed. No force can act there.")));
        }
        let kraft = ["x", "y", "z"].map(|a| zahl(&f(&format!("kraft_{a}")), 0.0));
        if kraft == [0.0; 3] {
            return Err(fehler(&f("kraft_z"), tx!("Diese Kraft ist null. Mindestens eine Richtung ausfüllen.", "This force is zero. Fill in at least one direction.")));
        }
        lasten.push((an, kraft));
    }
    let mut gewollt = lasten.len();
    if p["richtung"] == "alle" {
        // Jede Kraft einmal längs, einmal quer, einmal hoch: das Teil hält sie dann aus jeder Richtung
        lasten = lasten.into_iter().flat_map(|(an, k)| {
            let staerke = kern::dot(k, k).sqrt();
            (0..3).map(move |a| { let mut q = [0.0; 3]; q[a] = staerke; (an.clone(), q) })
        }).collect();
        // Mehrere Kräfte an denselben Lagern: nur die stärkste zählt
        let mut kurz: Vec<(Vec<usize>, V)> = Vec::new();
        for (an, k) in lasten {
            match kurz.iter_mut().find(|x| x.0 == an && (0..3).all(|a| (x.1[a] == 0.0) == (k[a] == 0.0))) {
                Some(x) => (0..3).for_each(|a| x.1[a] = x.1[a].max(k[a])),
                None => kurz.push((an, k)),
            }
        }
        lasten = kurz;
        gewollt = lasten.len();
    } else if p["richtung"] != "nur" {
        // Quer zur ersten Kraft, möglichst entlang der Achse des Lagers
        let (an, k) = lasten[0].clone();
        let staerke = lasten.iter().map(|l| kern::dot(l.1, l.1).sqrt()).fold(0.0, f32::max);
        let kk = kern::dot(k, k);
        let quer = lager[an[0]].rund.map(|z| z.a).into_iter().chain([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]).find_map(|a| {
            let t = kern::dot(a, k) / kk;
            let q = [0, 1, 2].map(|i| a[i] - t * k[i]);
            let l = kern::dot(q, q).sqrt();
            (l > 0.5).then(|| q.map(|x| 0.3 * staerke * x / l))
        });
        lasten.extend(quer.map(|q| (an, q)));
    }
    let mut hindernisse = Vec::new();
    for name in p["hindernis"].as_array().into_iter().flatten().filter_map(name_von) {
        // Ein Körper mit gewählter Fläche ist ohnehin tabu
        if lager.iter().any(|l| l.name == name && l.flaeche.is_some()) { continue }
        if lager.iter().any(|l| l.name == name) {
            return Err(fehler("hindernis", tx!("„{name}“ ist schon als Lager gewählt.", "“{name}” is already picked as a bearing.")));
        }
        let n = netz_lesen_grob(name, "hindernis", &[0.1, 0.3, 1.0])?;
        lage_pruefen(name, &n, "hindernis", 0.02)?;
        hindernisse.push(n);
    }
    let stoff = stoff_aus(p);
    let menge = match p["menge"].as_str() {
        Some("wenig") => Menge::Streben(0.6),
        Some("viel") => Menge::Streben(1.6),
        Some("gramm") => Menge::Volumen(zahl("gramm", 100.0) / stoff.3 * 1000.0),
        _ => Menge::Streben(1.0),
    };
    let (elemente, runden) = match p["genauigkeit"].as_str() { Some("grob") => (16_000, 24), Some("fein") => (80_000, 36), _ => (40_000, 30) };
    let erstes = lager[fest[0]].name.clone();
    let mut a = verbinden::Auftrag {
        lager, fest, lasten, hindernisse, abstand: zahl("abstand", 3.0), rand: zahl("rand", 4.0), dicke: zahl("mindestdicke", 6.0),
        menge, zugang: p["zugang"] != false, eben: p["eben"] != false,
        gleich: ["gleich_x", "gleich_y", "gleich_z"].map(|n| p[n] == true), platz: zahl("platz", 0.0), elemente, runden, e_modul: stoff.1, verzweigt: p["verzweigt"] == true,
    };
    a.naehte_schliessen();
    let f = a.bauen(|t, was| control::progress(t, was)).map_err(|e| fehler("fest", e))?;
    let gramm = f.netz.volumen() as f32 / 1000.0 * stoff.3;
    let weg = f.werte.iter().take(gewollt).map(|w| w.0).fold(0.0, f32::max);
    let reserve = stoff.2 / f.werte.iter().map(|w| w.1).fold(0.0, f32::max).max(1e-6);
    user_storage::set("form", &p.to_string())?;
    user_storage::set("werkzeug", "\"verbinden\"")?;
    // „Verzweigte Streben“ gewünscht, ging hier aber nicht: das soll man am Namen sehen
    let ohne = if a.verzweigt && !f.verzweigt { tx!(", unverzweigt", ", not branched") } else { String::new() };
    ablegen(p, &f.netz, Some(&f.belastung), &tx!("Verbindung", "Connection"),
        &tx!("Verbindung ({gramm:.0} g, {}{ohne})", "Connection ({gramm:.0} g, {}{ohne})", zustand(weg, reserve)), &erstes, false)?;
    Ok(json!({
        "gramm": (gramm * 10.0).round() / 10.0,
        "verformung_mm": f.werte.iter().map(|w| w.0).collect::<Vec<_>>(),
        "spannung_mpa": f.werte.iter().map(|w| w.1).collect::<Vec<_>>(),
        "reserve": reserve, "verzweigt": f.verzweigt,
        "runde_lager": a.lager.iter().filter(|l| l.rund.is_some()).count(),
        "wuerfel_mm": f.schritt, "dreiecke": f.netz.d.len(), "lose_teile": f.lose, "cg": f.cg
    }).to_string())
}

/// Öffnet „Generatives Design“ oder „Lager verbinden“ mit allem, was beim letzten Mal eingestellt war.
fn wieder() -> Result<String, PluginError> {
    let Some(letzte) = user_storage::get("form")? else {
        return Err(PluginError::Unsupported(tx!("Es gibt noch keine letzte Form. Bitte zuerst „Generatives Design“ oder „Lager verbinden“ benutzen.", "There is no last shape yet. Please use Generative Design or Connect Bearings first.")));
    };
    let mut p: Value = serde_json::from_str(&letzte).unwrap_or(Value::Null);
    // Feld aus 0.4.0, heißt jetzt „Kraft kommt aus“
    if let Some(false) = p.as_object_mut().and_then(|o| o.remove("seitlich")).and_then(|x| x.as_bool()) {
        p["richtung"] = json!("nur");
    }
    let letzte = p.to_string();
    let werkzeug = user_storage::get("werkzeug")?.is_some_and(|w| w.contains("verbinden"));
    let werkzeug = if werkzeug { "verbinden" } else { "form" };
    let koerper = name_von(&p[if werkzeug == "form" { "koerper" } else { "fest" }][0]).or(name_von(&p["fest_flaechen"][0])).unwrap_or("");
    // Der Bauraum ist nach dem Einfügen ausgeblendet; zum Ändern muss er wieder zu sehen sein
    run("browser.visibility", json!({"visible": true, "items": [koerper]})).map_err(|_| PluginError::Unsupported(
        tx!("Der Körper „{koerper}“ der letzten Form ist nicht in diesem Entwurf. Bitte den passenden Entwurf öffnen.", "The body “{koerper}” of the last shape is not in this design. Please open the matching design.")
    ))?;
    // Die alte Form steckt genau im Bauraum und später in der neuen: ausblenden, nicht löschen.
    // Gibt es sie nicht mehr, ist auch gut.
    if let Some(e) = user_storage::get("ergebnis")?.and_then(|e| serde_json::from_str::<Value>(&e).ok()) {
        if e["original"] == koerper {
            let _ = run("browser.visibility", json!({"visible": false, "items": [e["koerper"]]}));
            if e["farben"].as_array().is_some_and(|f| !f.is_empty()) {
                let _ = run("browser.visibility", json!({"visible": false, "items": e["farben"]}));
            }
        }
    }
    // Skripte haben keine Fenster; sie bekommen die Einstellungen zurück
    if p["danach_einfuegen"] == false {
        return Ok(json!({"koerper": koerper, "werkzeug": werkzeug, "einstellungen": p}).to_string());
    }
    forms::open(werkzeug, &letzte)?;
    Ok(json!({"koerper": koerper}).to_string())
}

fn bauen(p: &Value) -> Result<String, PluginError> {
    let zahl = |n: &str, sonst: f32| p[n].as_f64().map_or(sonst, |x| x as f32);
    let text = |n: &str, sonst: &'static str| p[n].as_str().map_or(sonst.to_string(), str::to_string);
    let achse = |n: &str| match p[n].as_str() { Some("x") => 0, Some("y") => 1, _ => 2 };
    let (koerper, teil) = teil_lesen(p)?;
    let koerper = koerper.as_str();

    let (haut_art, verlauf_art) = (text("haut", "geschlossen"), text("verlauf", "kein"));
    let liste = if haut_art == "offen" || verlauf_art == "flaechen" {
        run("model.faces", json!({"body": koerper}))?
    } else {
        Value::Null
    };
    let hautdicke = zahl("hautdicke", 1.6);
    let haut = match haut_art.as_str() {
        "keine" => Haut::Keine,
        "offen" => {
            let f = flaechen(p, "offene_flaechen", koerper, &teil, &liste)?;
            if f.is_empty() {
                return Err(fehler("offene_flaechen", tx!("Bitte mindestens eine Fläche anklicken, die offen bleiben soll.", "Please pick at least one face to leave open.")));
            }
            if f.len() == teil.d.len() { Haut::Keine } else { Haut::Offen(hautdicke, f) }
        }
        _ => Haut::Geschlossen(hautdicke),
    };
    let verlauf = match verlauf_art.as_str() {
        "rand" => Verlauf::Rand,
        "achse" => Verlauf::Achse(achse("verlauf_achse"), p["dick_oben"] != true),
        "flaechen" => {
            let f = flaechen(p, "dicke_flaechen", koerper, &teil, &liste)?;
            if f.is_empty() {
                return Err(fehler("dicke_flaechen", tx!("Bitte die Flächen anklicken, an denen das Gitter dicker werden soll, zum Beispiel Schraubenlöcher.", "Please pick the faces where the lattice should get thicker, for example screw holes.")));
            }
            Verlauf::Flaechen(f)
        }
        _ => Verlauf::Kein,
    };
    let art = Art::aus(&text("gitter", "gyroid")).ok_or_else(|| fehler("gitter", tx!("Diese Gitterart gibt es nicht.", "There is no such lattice type.")))?;
    let (lo, hi) = teil.kasten();
    let staerke = zahl("staerke", 1.2);
    let a = Auftrag {
        gitter: Gitter {
            art, zelle: zahl("zelle", 10.0), achse: achse("achse"),
            mitte: [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k])), startwert: zahl("startwert", 1.0) as u32,
        },
        staerke, staerke_dick: zahl("staerke_dick", 2.4), verlauf, reichweite: zahl("reichweite", 10.0).max(0.1), haut,
    };
    let dickste = if matches!(a.verlauf, Verlauf::Kein) { staerke } else { staerke.max(a.staerke_dick) };
    if dickste > 0.8 * a.gitter.zelle {
        return Err(fehler("staerke", tx!("Die Wände sind fast so dick wie die Zelle. Größere Zelle oder dünnere Wände wählen.", "The walls are almost as thick as the cell. Use a larger cell or thinner walls.")));
    }
    let fein = match text("feinheit", "mittel").as_str() { "grob" => 0.75, "fein" => 1.5, _ => 1.0 };
    let h = a.schritt(&teil, fein, bau::PUNKTE).map_err(|e| fehler("staerke", e))?;

    if run("plugin.preview", json!({})).is_ok_and(|v| v["preview"] == true) {
        vorschau(&a, &teil, koerper)?;
        return Ok(json!({"vorschau": true}).to_string());
    }

    let e = a.bauen(&teil, h, |f, t| control::progress(f, t)).map_err(|e| fehler("staerke", e))?;
    let anteil = 100.0 * e.netz.volumen() / teil.volumen();
    let name = tx!("Gitter {koerper}", "Lattice {koerper}");
    ablegen(p, &e.netz, None, &name, &tx!("{name} ({anteil:.0} % Material)", "{name} ({anteil:.0} % material)"), koerper, true)?;
    Ok(json!({
        "material_prozent": (anteil * 10.0).round() / 10.0,
        "dreiecke": e.netz.d.len(),
        "aufloesung_mm": (e.schritt * 1000.0).round() / 1000.0,
        "lose_teile": e.lose
    }).to_string())
}

fn einfuegen(p: &Value) -> Result<String, PluginError> {
    let bunt = user_storage::get("farben")?.and_then(|t| serde_json::from_str::<Option<String>>(&t).ok().flatten());
    if p["farben"] == true && bunt.is_none() {
        return Err(fehler("farben", tx!("Zu dieser Form gibt es keine Farben. Bitte neu rechnen und dabei „Belastung in Farbe zeigen“ anhaken.", "There are no colours for this shape. Please compute it again with “Show stress in colour” ticked.")));
    }
    let r = run("file.insert_mesh", json!({"path": format!("grant:{ABLAGE}/formwerk.gltf"), "up": "z"}))
        .map_err(|e| match e {
            PluginError::CommandFailed(f) if f.reason.contains("os error 2") =>
                fehler("name", tx!("Es ist noch nichts gerechnet. Bitte zuerst „Gitter“, „Generatives Design“ oder „Lager verbinden“ ausführen.", "Nothing has been computed yet. Please run Lattice, Generative Design or Connect Bearings first.")),
            e => e,
        })?;
    let mut koerper = r["bodies"][0].as_str().unwrap_or("").to_string();
    if p["volumenkoerper"] == true {
        let k = run("mesh.convert", json!({"body": koerper}))?;
        if let Some(n) = k["created_bodies"][0].as_str() {
            koerper = n.to_string();
        }
    }
    let original = p["original"].as_str().unwrap_or("");
    if p["ausblenden"] != false && !original.is_empty() {
        run("browser.visibility", json!({"visible": false, "items": [original]}))?;
    }
    if let Some(name) = p["name"].as_str().filter(|n| !n.trim().is_empty() && !r["component"].is_null()) {
        // Nur ein sprechender Name, das Ergebnis steht auch ohne
        let _ = run("component.rename", json!({"component": r["component"], "name": name}));
    }
    let mut farben = Value::Null;
    if let Some(titel) = bunt.filter(|_| p["farben"] == true) {
        let r = run("file.insert_mesh", json!({"path": format!("grant:{ABLAGE}/farbe.gltf"), "up": "z"}))?;
        farben = r["bodies"].clone();
        if !r["component"].is_null() {
            let _ = run("component.rename", json!({"component": r["component"], "name": titel}));
        }
        // Beide liegen genau aufeinander: die Form selbst ausblenden, sonst flimmert es
        run("browser.visibility", json!({"visible": false, "items": [koerper]}))?;
    }
    // Bleibt das Original sichtbar, lässt SolidCraft das versteckte Feld weg; „Letzte Form ändern“
    // braucht den Namen trotzdem
    let zu = user_storage::get("original")?.and_then(|t| serde_json::from_str::<String>(&t).ok()).filter(|_| original.is_empty()).unwrap_or(original.to_string());
    user_storage::set("ergebnis", &json!({"original": zu, "koerper": koerper, "farben": farben}).to_string())?;
    Ok(json!({"koerper": koerper, "farben": farben}).to_string())
}

impl Guest for Plugin {
    fn execute(eintrag: String, params: String) -> Result<String, PluginError> {
        let p = serde_json::from_str(&params).map_err(|e| fehler("params", e))?;
        match eintrag.as_str() {
            "einfuegen" => einfuegen(&p),
            "form" => formen(&p),
            "verbinden" => verbinden_eintrag(&p),
            "wieder" => wieder(),
            _ => bauen(&p),
        }
    }
}

export!(Plugin);
