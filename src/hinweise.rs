//! Hinweise unter den Dialogfeldern: was noch zu wählen ist, wohin eine Kraft zeigt und was in
//! zugeklappten Abschnitten eingestellt ist. Ein Pfeil am Bauteil geht nicht, weil SolidCraft bei
//! langen Rechnungen keine Vorschau zulässt.

use serde_json::{Map, Value, json};

fn gewaehlt<'a>(p: &'a Value, feld: &str) -> &'a [Value] { p[feld].as_array().map_or(&[], Vec::as_slice) }

/// „Zeigt nach unten (−Z) und rechts (+X), rund 51 kg“
fn kraft(p: &Value, ende: &str) -> String {
    let k = ["x", "y", "z"].map(|a| p[format!("kraft_{a}{ende}")].as_f64().unwrap_or(0.0));
    let staerke = k.iter().map(|x| x * x).sum::<f64>().sqrt();
    if staerke == 0.0 {
        return tx!("Noch keine Kraft eingetragen", "No force entered yet");
    }
    let kg = staerke / 9.81;
    let kg = if kg < 10.0 { format!("{kg:.1}") } else { format!("{kg:.0}") };
    let kg = if cfg!(feature = "englisch") { kg } else { kg.replace('.', ",") };
    if p["richtung"] == "alle" {
        return tx!("Wirkt aus allen Richtungen, jeweils rund {kg} kg", "Acts from all directions, about {kg} kg each");
    }
    let wohin = [
        [tx!("rechts (+X)", "right (+X)"), tx!("links (−X)", "left (−X)")],
        [tx!("hinten (+Y)", "back (+Y)"), tx!("vorn (−Y)", "front (−Y)")],
        [tx!("oben (+Z)", "up (+Z)"), tx!("unten (−Z)", "down (−Z)")],
    ];
    // Die stärkste Richtung zuerst, Kleinkram weglassen
    let mut achsen: Vec<usize> = (0..3).filter(|a| k[*a].abs() > 0.05 * staerke).collect();
    achsen.sort_by(|a, b| k[*b].abs().total_cmp(&k[*a].abs()));
    let worte: Vec<&str> = achsen.iter().map(|a| wohin[*a][usize::from(k[*a] < 0.0)].as_str()).collect();
    let wohin = worte.join(&tx!(" und ", " and "));
    tx!("Zeigt nach {wohin}, rund {kg} kg", "Points {wohin}, about {kg} kg")
}

/// Was in zugeklappten Abschnitten von der Vorgabe abweicht und die Form stark ändert
fn zugeklappt(p: &Value) -> Option<String> {
    let mut an = Vec::new();
    let gleich: Vec<&str> = [("gleich_x", "X"), ("gleich_y", "Y"), ("gleich_z", "Z")].iter().filter(|g| p[g.0] == true).map(|g| g.1).collect();
    if !gleich.is_empty() {
        let g = gleich.join(", ");
        an.push(tx!("spiegelgleich in {g}", "mirrored in {g}"));
    }
    if p["druck"].as_str().is_some_and(|d| d != "nein") {
        an.push(tx!("Druckrichtung", "print direction"));
    }
    if p["flach"] == true {
        an.push(tx!("überall gleich dick", "same thickness everywhere"));
    }
    let an = an.join(", ");
    (!an.is_empty()).then(|| tx!("Weiter unten eingeschaltet: {an}", "Switched on further down: {an}"))
}

/// Antwort an den Dialog: je Feld höchstens ein Hinweis. Werte bleiben immer unberührt.
pub fn alle(eintrag: &str, p: &Value) -> Value {
    let mut aus = Map::new();
    let mut sag = |feld: &str, text: String| { aus.insert(feld.to_string(), json!({"hint": text})); };
    let leer = |feld: &str| gewaehlt(p, feld).is_empty();
    // Dieselbe Stelle fest und belastet: gleich sagen, nicht erst nach „Rechnen“
    let doppelt = |last: &str, fest: &str| gewaehlt(p, last).iter().any(|a| gewaehlt(p, fest).iter()
        .any(|b| a["body"] == b["body"] && a["index"] == b["index"] && a["name"] == b["name"]));
    let schon_fest = || tx!("Ist schon als fest gewählt, dort kann keine Kraft wirken", "Already picked as fixed, no force can act there");
    let (lager, flaechen) = match (eintrag, p["anschluss"].as_str()) {
        ("form", _) => (false, true),
        ("verbinden", Some("flaechen")) => (false, true),
        ("verbinden", Some("beides")) => (true, true),
        ("verbinden", _) => (true, false),
        _ => return Value::Object(aus),
    };
    let (fest_f, last_f) = if eintrag == "form" { ("fest", "last") } else { ("fest_flaechen", "last_flaechen") };
    if eintrag == "form" && leer("koerper") {
        sag("koerper", tx!("Vollen Klotz anklicken, die Bohrungen müssen schon drin sein", "Click a solid block that already has its holes"));
    }
    // Bei „Beides“ reicht eines der zwei Felder
    let offen = |a: &str, b: &str| (!lager || leer(a)) && (!flaechen || leer(b));
    if offen("fest", fest_f) {
        if lager { sag("fest", tx!("Bolzen oder Lager anklicken, die sich nicht bewegen", "Click the pins or bearings that do not move")) }
        if flaechen { sag(fest_f, tx!("Wo ist es angeschraubt? Zum Beispiel innen in die Schraubenlöcher klicken", "Where is it bolted on? For example click inside the screw holes")) }
    }
    if offen("last", last_f) {
        if lager { sag("last", tx!("Bolzen oder Lager anklicken, an dem gezogen oder gedrückt wird", "Click the pin or bearing that is pulled or pushed")) }
        if flaechen { sag(last_f, tx!("Wo wird gezogen oder gedrückt? Zum Beispiel innen in die Lagerbohrung klicken", "Where is it pulled or pushed? For example click inside the bearing bore")) }
    }
    let anzahl = p["lastfaelle"].as_str().and_then(|x| x.parse().ok()).unwrap_or(1usize).clamp(1, 4);
    for i in 1..=anzahl {
        let ende = if i == 1 { String::new() } else { format!("_{i}") };
        sag(&format!("kraft_z{ende}"), kraft(p, &ende));
        for (an, last, fest) in [(lager, "last", "fest"), (flaechen, last_f, fest_f)] {
            let last = format!("{last}{ende}");
            if an && doppelt(&last, fest) { sag(&last, schon_fest()) }
        }
    }
    if eintrag == "form" && p["flach"] == true && p["rund"] == true {
        sag("rund", tx!("Ohne Wirkung, solange „Überall gleich dick“ an ist", "No effect while “Same thickness everywhere” is on"));
    }
    if let Some(t) = zugeklappt(p) { sag("farben", t) }
    Value::Object(aus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hinweis(e: &str, p: Value, feld: &str) -> Option<String> { alle(e, &p)[feld]["hint"].as_str().map(str::to_string) }

    #[test]
    fn kraft_in_worten() {
        let k = |p: Value| hinweis("form", p, "kraft_z").unwrap();
        assert_eq!(k(json!({"kraft_z": -500})), "Zeigt nach unten (−Z), rund 51 kg");
        assert_eq!(k(json!({"kraft_x": 30, "kraft_z": 20})), "Zeigt nach rechts (+X) und oben (+Z), rund 3,7 kg");
        assert_eq!(k(json!({"kraft_y": -500, "kraft_x": 1})), "Zeigt nach vorn (−Y), rund 51 kg");
        assert_eq!(k(json!({})), "Noch keine Kraft eingetragen");
        assert_eq!(hinweis("verbinden", json!({"kraft_z": -500, "richtung": "alle"}), "kraft_z").unwrap(), "Wirkt aus allen Richtungen, jeweils rund 51 kg");
        assert_eq!(hinweis("form", json!({"lastfaelle": "1"}), "kraft_z_2"), None);
        assert!(hinweis("form", json!({"lastfaelle": "2", "kraft_x_2": -9.81}), "kraft_z_2").unwrap().contains("links (−X), rund 1,0 kg"));
    }

    #[test]
    fn auswahl() {
        let f = |i: u32| json!([{"type": "face", "body": "Body1", "index": i}]);
        assert!(hinweis("form", json!({}), "fest").is_some());
        assert!(hinweis("form", json!({"fest": f(1)}), "fest").is_none());
        assert!(hinweis("form", json!({"fest": f(1), "last": f(2)}), "last").is_none());
        assert!(hinweis("form", json!({"fest": f(1), "last": f(1)}), "last").unwrap().contains("schon als fest"));
        // Verstecktes Feld bekommt nichts, bei „Beides“ reicht eines
        assert!(hinweis("verbinden", json!({"anschluss": "flaechen"}), "fest").is_none());
        assert!(hinweis("verbinden", json!({"anschluss": "beides", "fest_flaechen": f(1)}), "fest").is_none());
        let b = |n: &str| json!([{"type": "body", "name": n}]);
        assert!(hinweis("verbinden", json!({"fest": b("A"), "last": b("A")}), "last").unwrap().contains("schon als fest"));
        assert!(hinweis("verbinden", json!({"fest": b("A"), "last": b("B")}), "last").is_none());
        assert_eq!(alle("gitter", &json!({})), json!({}));
    }

    #[test]
    fn zugeklapptes_bleibt_sichtbar() {
        assert_eq!(hinweis("form", json!({"druck": "nein"}), "farben"), None);
        assert_eq!(hinweis("form", json!({"gleich_x": true, "gleich_z": true, "druck": "unten"}), "farben").unwrap(), "Weiter unten eingeschaltet: spiegelgleich in X, Z, Druckrichtung");
    }

    /// Jedes angesprochene Feld gibt es im Dialog; sonst verwirft SolidCraft alle Hinweise
    #[test]
    fn felder_gibt_es() {
        let m: Value = serde_json::from_str(include_str!("../package/plugin.json")).unwrap();
        for e in ["form", "verbinden"] {
            let da = m["runtime"]["entries"].as_array().unwrap().iter().find(|x| x["name"] == e).unwrap();
            for a in ["lager", "flaechen", "beides"] {
                let p = json!({"anschluss": a, "lastfaelle": "4", "flach": true, "rund": true, "gleich_x": true});
                for (feld, h) in alle(e, &p).as_object().unwrap() {
                    assert!(da["input_schema"]["properties"][feld].is_object(), "{e}: {feld}");
                    assert!(h["hint"].as_str().unwrap().len() < 1024);
                }
            }
        }
    }
}
