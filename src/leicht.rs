//! „So leicht wie möglich“: sucht die kleinste Materialmenge, bei der die verlangte Reserve noch
//! herauskommt. Erst grob gerechnet einkreisen, dann mit der gewählten Genauigkeit nachstellen.

/// Ein gerechneter Versuch
pub struct Versuch<F> {
    pub form: F,
    /// Kleinste Reserve
    pub reserve: f32,
    /// Volumen (mm³)
    pub volumen: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ausgang {
    /// Leichter ginge es nur mit weniger Reserve
    Gefunden,
    /// Noch leichter geht mit dieser Strebendicke nicht, auch wenn die Reserve größer ist als verlangt
    Duennste,
    /// Hält mehr als verlangt, aber Zeit oder Versuche waren zu Ende: vielleicht ginge es noch leichter
    Bisher,
    /// Auch mit viel Material (oder in der erlaubten Zeit) wird die Reserve nicht erreicht
    Zuwenig,
}

pub struct Suche {
    /// Erste Menge und kleinste und größte erlaubte
    pub start: f32,
    pub grenzen: (f32, f32),
    pub reserve: f32,
    /// Erst grob einkreisen; `false`, wenn ohnehin grob gerechnet wird
    pub zweistufig: bool,
    /// So viel länger dauert eine feine Rechnung ungefähr
    pub feiner: f32,
}

/// Mehr Reserve als verlangt, die noch als getroffen gilt
const LUFT: f32 = 1.15;
/// Ab so viel mehr Reserve als verlangt ist sie nicht mehr der Grund, warum es nicht leichter geht
const SPRUNG: f32 = 1.3;

struct Stand<F> {
    /// Leichtester Versuch, der hält, und seine Menge
    gut: Option<(f32, Versuch<F>)>,
    /// Größte Menge, die nicht reicht, mit ihrer Reserve (None = keine brauchbare Form)
    schlecht: Option<(f32, Option<f32>)>,
    /// Der beste von denen, die nicht reichen
    beste: Option<(f32, Versuch<F>)>,
    ausgang: Ausgang,
}

impl Suche {
    /// `rechnen(menge, fein, anteil)` baut eine Form, `anteil` = (Anfang, Länge) im Fortschritt.
    /// `verbraucht()` sagt, wie viel vom Zeit- und Rechenbudget weg ist (0..1).
    pub fn los<F>(&self, mut rechnen: impl FnMut(f32, bool, (f32, f32)) -> Result<Versuch<F>, String>, verbraucht: impl Fn() -> f32) -> Result<(Versuch<F>, Ausgang), String> {
        let (mut ab, mut teuer) = (self.start, 0.0f32);
        let mut vorab = None;
        if self.zweistufig {
            let s = self.kreisen(ab, 6, false, (0.0, 0.3), &mut teuer, &mut rechnen, &verbraucht);
            // Gibt es grob gar keine brauchbare Form, kann es fein trotzdem eine geben
            if let Ok(s) = s {
                ab = s.gut.as_ref().or(s.beste.as_ref()).map_or(ab, |x| x.0);
                vorab = Some(s);
            }
            teuer *= self.feiner;
        }
        let bereich = if self.zweistufig { (0.3, 0.65) } else { (0.0, 0.95) };
        match (self.kreisen(ab, if self.zweistufig { 4 } else { 7 }, true, bereich, &mut teuer, &mut rechnen, &verbraucht), vorab) {
            (Ok(s), _) | (Err(_), Some(s)) => {
                let a = s.ausgang;
                s.gut.or(s.beste).map(|x| (x.1, a)).ok_or_else(String::new)
            }
            (Err(e), None) => Err(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn kreisen<F>(&self, start: f32, hoechstens: usize, fein: bool, (von, lang): (f32, f32), teuer: &mut f32,
        rechnen: &mut impl FnMut(f32, bool, (f32, f32)) -> Result<Versuch<F>, String>, verbraucht: &impl Fn() -> f32) -> Result<Stand<F>, String> {
        let (lo, hi) = self.grenzen;
        let mut s = Stand { gut: None, schlecht: None, beste: None, ausgang: Ausgang::Gefunden };
        let mut v = start.clamp(lo, hi);
        let mut fehler = (0, String::new());
        for i in 0..hoechstens {
            let vorher = verbraucht();
            // Reicht das Budget nicht sicher für noch eine, lieber abgeben, was da ist
            if vorher + 1.3 * *teuer > 0.93 { break }
            let e = rechnen(v, fein, (von + lang * i as f32 / hoechstens as f32, lang / hoechstens as f32));
            *teuer = teuer.max(verbraucht() - vorher);
            match e {
                Ok(x) if x.reserve >= self.reserve => {
                    // Weniger bestellt, aber gleich schwer: die Strebendicke lässt nicht mehr zu
                    let steht = s.gut.as_ref().is_some_and(|(w, alt)| v < 0.9 * w && x.volumen > 0.98 * alt.volumen);
                    if !steht || s.gut.as_ref().is_some_and(|(_, alt)| x.volumen < alt.volumen) { s.gut = Some((v, x)) }
                    if steht { s.ausgang = Ausgang::Duennste; return Ok(s) }
                }
                Ok(x) => {
                    if s.schlecht.is_none_or(|q| q.0 < v) { s.schlecht = Some((v, Some(x.reserve))) }
                    if s.beste.as_ref().is_none_or(|b| b.1.reserve < x.reserve) { s.beste = Some((v, x)) }
                }
                Err(e) => {
                    if s.schlecht.is_none_or(|q| q.0 < v) { s.schlecht = Some((v, None)) }
                    // Dreimal nichts: dann liegt es nicht an der Menge
                    fehler = (fehler.0 + 1, e);
                    if fehler.0 >= 3 && s.gut.is_none() && s.beste.is_none() { return Err(fehler.1) }
                }
            }
            // Die Reserve wächst ungefähr mit Menge hoch 1,5; gezielt wird etwas über das Verlangte
            let ziel = 1.06 * self.reserve;
            let sprung = |r: f32| (ziel / r.max(1e-6)).powf(1.0 / 1.5);
            v = match (&s.gut, s.schlecht) {
                (Some((g, x)), None) => {
                    if x.reserve <= LUFT * self.reserve { return Ok(s) }
                    if *g <= 1.001 * lo { s.ausgang = Ausgang::Duennste; return Ok(s) }
                    (g * sprung(x.reserve).max(0.35)).max(lo)
                }
                (Some((g, x)), Some((b, r))) => {
                    if x.reserve <= LUFT * self.reserve { return Ok(s) }
                    if *g < 1.06 * b { break }
                    let t = r.filter(|r| x.reserve > 1.01 * r).map_or(0.5, |r| (ziel / r).ln() / (x.reserve / r).ln());
                    b * (g / b).powf(t.clamp(0.2, 0.8))
                }
                (None, Some((b, r))) => {
                    if b >= 0.999 * hi { break }
                    (b * r.map_or(1.5, |r| sprung(r).clamp(1.12, 2.5))).min(hi)
                }
                (None, None) => v,
            };
        }
        if s.gut.is_none() {
            if s.beste.is_none() { return Err(fehler.1) }
            s.ausgang = Ausgang::Zuwenig;
        }
        if let Some((g, _)) = s.gut.as_ref().filter(|x| x.1.reserve > SPRUNG * self.reserve) {
            // Etwas weniger Material hält nicht, hier ist aber noch viel Reserve: dazwischen reißen Streben ab
            s.ausgang = if s.schlecht.is_some_and(|b| *g < 1.12 * b.0) { Ausgang::Duennste } else { Ausgang::Bisher };
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn suche(reserve: f32, zweistufig: bool) -> Suche { Suche { start: 0.3, grenzen: (0.05, 0.8), reserve, zweistufig, feiner: 4.0 } }

    /// Reserve = k v^n, darunter reißt es ab `min`
    fn proben(s: Suche, k: f32, n: f32, min: f32, kosten: f32) -> (f32, f32, Ausgang, usize) {
        let (zeit, wie) = (Cell::new(0.0), RefCell::new(Vec::new()));
        let (x, a) = s.los(|v, fein, p| {
            assert!(p.0 >= 0.0 && p.0 + p.1 <= 0.96);
            zeit.set(zeit.get() + if fein { kosten } else { 0.25 * kosten });
            wie.borrow_mut().push(v);
            if v < min { return Err("zu wenig".into()) }
            // Fein gerechnet kommt weniger Reserve heraus
            Ok(Versuch { form: v, reserve: k * v.powf(n) * if fein { 0.85 } else { 1.0 }, volumen: v })
        }, || zeit.get()).unwrap();
        assert!(zeit.get() < 1.0);
        println!("{:?} -> {} Reserve {} {a:?}", wie.borrow(), x.form, x.reserve);
        (x.form, x.reserve, a, wie.borrow().len())
    }

    #[test]
    fn findet_die_leichteste() {
        for n in [1.0, 1.5, 2.5] {
            for zwei in [true, false] {
                for k in [12.0, 60.0] {
                    let (_, r, a, zahl) = proben(suche(3.0, zwei), k, n, 0.0, 0.05);
                    assert!((3.0..3.46).contains(&r) && a == Ausgang::Gefunden && zahl <= 9, "{r}");
                }
            }
        }
    }

    #[test]
    fn grenzen_werden_benannt() {
        // Unter 0,2 reißt es, dort ist aber noch viel Reserve
        let (v, _, a, _) = proben(suche(3.0, false), 500.0, 1.5, 0.2, 0.05);
        assert!((0.2..0.225).contains(&v) && a == Ausgang::Duennste);
        // Selbst mit allem reicht es nicht: das Beste zeigen und es sagen
        let (v, _, a, _) = proben(suche(3.0, true), 1.0, 1.0, 0.0, 0.05);
        assert!(v > 0.79 && a == Ausgang::Zuwenig);
        // Teure Rechnung: hört rechtzeitig auf und hat trotzdem etwas
        let (_, r, a, _) = proben(suche(3.0, true), 30.0, 1.5, 0.0, 0.33);
        assert!(r > 2.4 && a != Ausgang::Duennste);
        // Schon die ersten Versuche verbrauchen alles
        let (_, r, a, _) = proben(suche(3.0, false), 500.0, 1.5, 0.0, 0.45);
        assert!(r > 10.0 && a == Ausgang::Bisher);
    }

    #[test]
    fn falsche_eingaben_kommen_schnell_zurueck() {
        let zahl = Cell::new(0);
        let e = suche(3.0, false).los(|_, _, _| -> Result<Versuch<()>, String> { zahl.set(zahl.get() + 1); Err("kein Weg".into()) }, || 0.0);
        assert!(e.is_err_and(|e| e == "kein Weg") && zahl.get() == 3);
    }
}
