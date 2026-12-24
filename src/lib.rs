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
mod fem;
mod form;
mod gitter;
mod kern;

wit_bindgen::generate!({ path: "wit", world: "formwerk" });

use bau::{Auftrag, Haut, Verlauf};
use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::{commands, control, files, forms, user_storage};
use exports::craft::plugin::entry::Guest;
use form::{Formauftrag, Last};
use gitter::{Art, Gitter, V};
use kern::Netz;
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

fn netz_lesen(koerper: &str) -> Result<Netz, PluginError> {
    let mut letzter = None;
    for tol in [0.02, 0.05, 0.12, 0.3] {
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
                    if n.geschlossen() {
                        return Ok(n);
                    }
                }
            }
            Err(e) => letzter = Some(e),
        }
    }
    Err(letzter.unwrap_or_else(|| fehler("koerper", tx!("Die Oberfläche dieses Körpers ist nicht geschlossen. Bitte einen Volumenkörper wählen.", "The surface of this body is not closed. Please pick a solid body."))))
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
    // Das Netz steht in Koordinaten der Komponente; verschobene Komponenten erkennen
    let probe: Vec<V> = teil.p.iter().step_by(teil.p.len() / 40 + 1).copied().collect();
    if naechste_flaechen(koerper, &probe)?.iter().any(|x| x.0.abs() > 0.01) {
        return Err(fehler("koerper", tx!("Der Körper liegt in einer verschobenen Komponente. Das geht nur in der unverschobenen Lage.", "The body is in a moved component. This only works in its original position.")));
    }
    Ok((koerper.to_string(), teil))
}

/// Legt das Ergebnis im Ordner ab und öffnet den Dialog zum Einfügen.
fn ablegen(p: &Value, netz: &Netz, name: &str, titel: &str, koerper: &str) -> Result<(), PluginError> {
    control::progress(0.96, &tx!("Ergebnis ablegen", "Saving the result"));
    // Immer dieselben Dateinamen: der Entwurf behält das Netz selbst, der Ordner läuft nicht voll
    let (kopf, dateien) = netz.gltf(name, "formwerk");
    for (i, d) in dateien.iter().enumerate() {
        files::write_file(ABLAGE, &format!("formwerk-{}.bin", i + 1), d)?;
    }
    files::write_file(ABLAGE, "formwerk.gltf", kopf.to_string().as_bytes())?;
    // SolidCraft legt die Dateien erst nach diesem Lauf in den Ordner. Darum fügt ein zweiter,
    // schon ausgefüllter Dialog sie ein. Skripte schalten „danach_einfuegen“ aus und rufen „einfuegen“ selbst auf
    // (dort gibt es keine Fenster, und die Anfrage würde den Lauf abbrechen).
    if p["danach_einfuegen"] != false {
        forms::open("einfuegen", &json!({
            "name": titel, "original": koerper, "ausblenden": true, "volumenkoerper": false
        }).to_string())?;
    }
    Ok(())
}

/// Werkstoffe: Name, E-Modul (MPa), Festigkeit (MPa, gedruckt eher vorsichtig)
const STOFFE: [(&str, f32, f32); 7] = [
    ("pla", 2800.0, 40.0), ("petg", 1900.0, 35.0), ("abs", 1900.0, 30.0), ("nylon", 1400.0, 35.0),
    ("alu", 70_000.0, 200.0), ("stahl", 210_000.0, 235.0), ("titan", 114_000.0, 830.0),
];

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
    let stoff = STOFFE.iter().find(|s| Some(s.0) == p["werkstoff"].as_str()).unwrap_or(&STOFFE[0]);
    let (elemente, runden) = match p["genauigkeit"].as_str() { Some("grob") => (18_000, 30), Some("fein") => (130_000, 50), _ => (50_000, 42) };
    let a = Formauftrag {
        fest, lasten, halten: wahl("halten")?, rand: zahl("rand", 4.0), anteil: zahl("material", 30.0) / 100.0,
        dicke: zahl("mindestdicke", 6.0), gleich: ["gleich_x", "gleich_y", "gleich_z"].map(|n| p[n] == true),
        elemente, runden, e_modul: stoff.1,
    };
    let f = a.bauen(&teil, |t, was| control::progress(t, was)).map_err(|e| fehler("material", e))?;
    let anteil = 100.0 * f.netz.volumen() / teil.volumen();
    let weg = f.werte.iter().map(|w| w.0).fold(0.0, f32::max);
    let druck = f.werte.iter().map(|w| w.1).fold(0.0, f32::max);
    let reserve = stoff.2 / druck.max(1e-6);
    let rund = |x: f32, n: f32| (x * n).round() / n;
    let komma = |x: f32| if cfg!(feature = "englisch") { x.to_string() } else { x.to_string().replace('.', ",") };
    // Für „Letzte Form ändern“
    user_storage::set("form", &p.to_string())?;
    ablegen(p, &f.netz, &tx!("Form {koerper}", "Shape {koerper}"),
        &tx!("Form {koerper} ({anteil:.0} % Material, gibt {} mm nach, Reserve {}-fach)",
            "Shape {koerper} ({anteil:.0} % material, gives {} mm, reserve {}x)",
            komma(rund(weg, 100.0)), if reserve > 99.0 { tx!("über 99", "over 99") } else { komma(rund(reserve, 10.0)) }), &koerper)?;
    Ok(json!({
        "material_prozent": (anteil * 10.0).round() / 10.0,
        "verformung_mm": f.werte.iter().map(|w| w.0).collect::<Vec<_>>(),
        "verformung_voll_mm": f.voll,
        "spannung_mpa": f.werte.iter().map(|w| w.1).collect::<Vec<_>>(),
        "reserve": reserve,
        "wuerfel_mm": f.schritt, "dreiecke": f.netz.d.len(), "lose_teile": f.lose, "cg": f.cg
    }).to_string())
}

/// Öffnet „Generatives Design“ mit allem, was beim letzten Mal eingestellt war.
fn wieder() -> Result<String, PluginError> {
    let Some(letzte) = user_storage::get("form")? else {
        return Err(PluginError::Unsupported(tx!("Es gibt noch keine letzte Form. Bitte zuerst „Generatives Design“ benutzen.", "There is no last shape yet. Please use Generative Design first.")));
    };
    let p: Value = serde_json::from_str(&letzte).unwrap_or(Value::Null);
    let koerper = p["koerper"][0]["body"].as_str().unwrap_or("");
    // Der Bauraum ist nach dem Einfügen ausgeblendet; zum Ändern muss er wieder zu sehen sein
    run("browser.visibility", json!({"visible": true, "items": [koerper]})).map_err(|_| PluginError::Unsupported(
        tx!("Der Körper „{koerper}“ der letzten Form ist nicht in diesem Entwurf. Bitte den passenden Entwurf öffnen.", "The body “{koerper}” of the last shape is not in this design. Please open the matching design.")
    ))?;
    // Die alte Form steckt genau im Bauraum und später in der neuen: ausblenden, nicht löschen.
    // Gibt es sie nicht mehr, ist auch gut.
    if let Some(e) = user_storage::get("ergebnis")?.and_then(|e| serde_json::from_str::<Value>(&e).ok()) {
        if e["original"] == koerper {
            let _ = run("browser.visibility", json!({"visible": false, "items": [e["koerper"]]}));
        }
    }
    // Skripte haben keine Fenster; sie bekommen die Einstellungen zurück
    if p["danach_einfuegen"] == false {
        return Ok(json!({"koerper": koerper, "einstellungen": p}).to_string());
    }
    forms::open("form", &letzte)?;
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
    ablegen(p, &e.netz, &name, &tx!("{name} ({anteil:.0} % Material)", "{name} ({anteil:.0} % material)"), koerper)?;
    Ok(json!({
        "material_prozent": (anteil * 10.0).round() / 10.0,
        "dreiecke": e.netz.d.len(),
        "aufloesung_mm": (e.schritt * 1000.0).round() / 1000.0,
        "lose_teile": e.lose
    }).to_string())
}

fn einfuegen(p: &Value) -> Result<String, PluginError> {
    let r = run("file.insert_mesh", json!({"path": format!("grant:{ABLAGE}/formwerk.gltf"), "up": "z"}))
        .map_err(|e| match e {
            PluginError::CommandFailed(f) if f.reason.contains("os error 2") =>
                fehler("name", tx!("Es ist noch nichts gerechnet. Bitte zuerst „Gitter“ oder „Generatives Design“ ausführen.", "Nothing has been computed yet. Please run Lattice or Generative Design first.")),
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
    user_storage::set("ergebnis", &json!({"original": original, "koerper": koerper}).to_string())?;
    Ok(json!({"koerper": koerper}).to_string())
}

impl Guest for Plugin {
    fn execute(eintrag: String, params: String) -> Result<String, PluginError> {
        let p = serde_json::from_str(&params).map_err(|e| fehler("params", e))?;
        match eintrag.as_str() {
            "einfuegen" => einfuegen(&p),
            "form" => formen(&p),
            "wieder" => wieder(),
            _ => bauen(&p),
        }
    }
}

export!(Plugin);
