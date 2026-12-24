# Formwerk

SolidCraft-Plugin für Leichtbau mit zwei Werkzeugen:

- **Generatives Design:** Du gibst Befestigungen und Kräfte an, das Plugin lässt nur dort Material
  stehen, wo es die Kräfte trägt.
- **Gitter:** Das Innere eines Bauteils wird durch ein Gitter ersetzt (Gyroid, Waben, Stäbe, Voronoi …).

## Einrichten

Einstellungen > Plugins > „Install plugin…“ und `formwerk.zip` wählen. SolidCraft fragt nach

- einem **Ordner „ablage“** (Lesen und Schreiben): darüber kommt das Ergebnis in den Entwurf. Ein leerer
  Ordner genügt, das Plugin überschreibt dort immer dieselben Dateien.
- der Befehlsgruppe **file** (Netz einfügen), **512 MB Speicher** und mehr **Rechenbudget (fuel)**.

## Generatives Design

1. **Bauraum zeichnen:** ein voller Klotz mit allen Bohrungen. Je mehr Platz, desto besser die Form.
2. „Generatives Design“ öffnen und den Klotz anklicken.
3. **Befestigung:** zum Beispiel die Innenflächen der Schraubenlöcher anklicken.
4. **Kraft:** die Fläche anklicken, an der sie zieht, und Newton eintragen (10 N sind etwa 1 kg,
   Z minus = nach unten). Bis zu vier Kräfte; das Teil wird für jede einzeln ausgelegt.
5. Material in Prozent wählen, „Form rechnen“, danach „Ergebnis einfügen“ bestätigen.

Tipps

- **„Letzte Form ändern“** öffnet den Dialog wieder mit allen Einstellungen und angeklickten Flächen vom
  letzten Mal. Nur noch ändern, was anders sein soll, und neu rechnen. Die alte Form wird nur
  ausgeblendet, zum Vergleichen kannst du sie wieder einblenden.
- Zuerst „Grob“ probieren, dann „Mittel“ oder „Fein“.
- Klobig? Weniger Material und kleinere Strebendicke. Zu zart? Umgekehrt.
- Kommt die Kraft auch mal von der Seite, eine zweite Kraft anlegen. Sonst ist das Teil dort schwach.
- Eine große Fläche als Befestigung behält überall ihren Rand. Meist sind die Löcher die bessere Wahl.
- „Gibt … mm nach“ meint die Stelle, an der die Kraft angreift.
- Immer nur eine Rechnung auf einmal, und das Ergebnis einfügen, bevor die nächste startet: Der Ordner
  „ablage“ enthält nur das letzte Ergebnis.
- Verformung und Reserve sind **Richtwerte** aus einem Würfelmodell: fest eingespannt, ohne Schichthaftung,
  Kerben, Dauerlast oder Knicken. Für alles, wovon Sicherheit abhängt, richtig nachrechnen und testen.

## Gitter

Körper anklicken, Gitter, Haut und Verstärkung einstellen. Die Vorschau schneidet das Bauteil auf.

- Bei geschlossener Haut bleibt die Außenform genau wie im Original.
- Harzdruck und Pulver: in geschlossener Haut bleibt Material gefangen, also Flächen offen lassen.

## Gut zu wissen

- Das Ergebnis ist ein Netz: gut zum Drucken, aber nicht mehr parametrisch. Nach einer Änderung am
  Original neu rechnen.
- „In Volumenkörper umwandeln“ geht bis 200.000 Dreiecke und dauert.
