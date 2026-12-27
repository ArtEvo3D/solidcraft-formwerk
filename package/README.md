# Formwerk

SolidCraft-Plugin für Leichtbau mit drei Werkzeugen:

- **Generatives Design:** Du gibst Befestigungen und Kräfte an, das Plugin lässt nur dort Material
  stehen, wo es die Kräfte trägt.
- **Lager verbinden:** Du zeichnest nur die Lager und was im Weg ist, das Plugin baut das Teil dazwischen.
- **Gitter:** Das Innere eines Bauteils wird durch ein Gitter ersetzt (Gyroid, Waben, Stäbe, Voronoi …).

## Einrichten

Einstellungen > Plugins > „Install plugin…“ und `formwerk.zip` wählen. SolidCraft fragt nach

- einem **Ordner „ablage“** (Lesen und Schreiben): darüber kommt das Ergebnis in den Entwurf. Ein leerer
  Ordner genügt, das Plugin überschreibt dort immer dieselben Dateien.
- der Befehlsgruppe **file** (Netz einfügen), **512 MB Speicher** und mehr **Rechenbudget (fuel)**.

## Generatives Design

1. **Bauraum zeichnen:** ein voller Klotz mit allen Bohrungen. Je mehr Platz, desto besser die Form.
2. „Generatives Design“ öffnen und den Klotz anklicken.
3. **Feste Flächen:** zum Beispiel die Innenflächen der Schraubenlöcher anklicken.
4. **Kraft an Fläche:** die Fläche anklicken, an der sie zieht, und Newton eintragen (10 N sind etwa 1 kg,
   Z minus = nach unten). Bis zu vier Kräfte; das Teil wird für jede einzeln ausgelegt.
5. Material in Prozent wählen, „Form rechnen“, danach „Ergebnis einfügen“ bestätigen.

Tipps

- Die grauen Zeilen unter den Feldern sagen, was anzuklicken ist und wohin die Kraft zeigt. Was man selten braucht,
  steckt zugeklappt unter „Symmetrie und Druck“ und „Erweitert“; ein Klick auf die Überschrift öffnet es.
- **„Letzte Form ändern“** öffnet den Dialog wieder mit allen Einstellungen und allem Angeklickten vom
  letzten Mal, auch bei „Lager verbinden“. Nur noch ändern, was anders sein soll, und neu rechnen. Die alte Form wird nur
  ausgeblendet, zum Vergleichen kannst du sie wieder einblenden.
- Zuerst „Grob“ probieren, dann „Mittel“ oder „Fein“.
- Klobig? Weniger Material und kleinere Strebendicke. Zu zart? Umgekehrt.
- Kommt die Kraft auch mal von der Seite, eine zweite Kraft anlegen. Sonst ist das Teil dort schwach.
- **So leicht wie möglich:** bei „Material“ einstellen und die gewünschte Reserve eintragen, zum Beispiel 3. Das Plugin sucht dann
  die leichteste Form, die das noch schafft. Es rechnet mehrere Formen, das dauert länger. Steht im Namen „leichteste Form bei
  dieser Strebendicke“, geht es nur mit kleinerer Strebendicke noch leichter. „Leichteste
  gefundene Form“ heißt: Zeit oder Versuche waren zu Ende, vielleicht geht es noch leichter. Gibt es auch bei „Lager verbinden“.
- **Liegt beim Drucken auf:** wähle die Seite, die auf der Druckplatte liegt. Die Form vermeidet dann Überhänge über 45 Grad.
  Bohrungen und Öffnungen, die du selbst gezeichnet hast, bleiben, wie sie sind.
  Platten mit „Überall gleich dick“ druckst du am besten flach liegend, dann brauchst du die Wahl nicht.
- **Belastung in Farbe zeigen:** auch bei „Lager verbinden“. Zeigt eine bunte Kopie der Form, Blau trägt wenig, Rot am meisten.
  Die Namen der farbigen Körper sind die Skala in MPa. Bei mehreren Lastfällen zählt überall der schlimmste. Die Form selbst
  ist solange ausgeblendet: zum Speichern oder Drucken die Belastung aus- und die Form einblenden. Es sind Richtwerte.
- **Rund und glatt:** Streben und Übergänge werden rund und kräftig wie bei einem Knochen, dünne Wände werden vermieden.
  Ist von Anfang an gesetzt; ohne Haken bleiben ebene Außenflächen und Kanten scharf. Gut für Laschen, Hebel und Halter. Auch Außenkanten an den Rändern um gewählte Flächen werden etwas gerundet.
- **Überall gleich dick:** für Platten. Die Form ist wie aus der Platte ausgeschnitten, Löcher gehen ganz hindurch. Gerechnet wird
  quer zur dünnsten Seite des Bauraums.
- Soll nur ein Stück einer Fläche fest sein oder Kraft bekommen: eine Skizze darauf zeichnen und die Fläche damit teilen (Split Face).
- Eine große Fläche als Befestigung behält überall ihren Rand. Meist sind die Löcher die bessere Wahl.
- „Gibt … mm nach“ meint die Stelle, an der die Kraft angreift.
- Immer nur eine Rechnung auf einmal, und das Ergebnis einfügen, bevor die nächste startet: Der Ordner
  „ablage“ enthält nur das letzte Ergebnis.
- Die Reserve ist die kleinste aus dreien: Werkstoff, Druckschichten (Kunststoff zählt quer dazu nur halb) und Knicken dünner
  Streben. Ist es nicht der Werkstoff, steht der Grund im Namen.
- Verformung und Reserve sind **Richtwerte** aus einem Würfelmodell: fest eingespannt, ohne Kerben, Dauerlast,
  Wärme und Druckqualität. Für alles, wovon Sicherheit abhängt, richtig nachrechnen und testen.

## Lager verbinden

Wenn du keinen Bauraum hast oder zeichnen willst, zum Beispiel für eine Motorradschwinge.

1. **Lager zeichnen:** je Bohrung ein Vollzylinder, so dick wie das Loch und so breit wie das Lager.
   Sie werden im fertigen Teil zu Bohrungen mit Ring außen herum.
2. **Hindernis zeichnen** oder einfügen, zum Beispiel das Rad. Darum wird herumgebaut.
3. „Lager verbinden“ öffnen, die festen Lager, das Hindernis und das Lager mit der Kraft anklicken.
4. Kraft ungefähr eintragen, Material wählen (wenig, mittel, viel oder Gramm) und rechnen.

- **Nur Flächen verbinden:** Oben bei „Verbinden“ auf „Nur gewählte Flächen“ stellen und zum Beispiel die zwei Seiten
  von zwei Platten anklicken, die sich ansehen. Die Streben wachsen direkt von Fläche zu Fläche, um die Platten herum
  wird nichts gebaut. Es dürfen auch mehrere einzelne Streben sein, die Platten halten sie zusammen. Mit „Beides“
  gehen Flächen und runde Lager in einem Teil.
- Den Platz außen herum sucht sich das Plugin selbst. Wird es zu ausladend, „Platz ringsum“ vorgeben.
- Ein Lager, das keine Kraft abbekommt, wird trotzdem mit einer Strebe verbunden.
- **„Kraft kommt aus“:** Für Halterungen „Allen Richtungen“ wählen, dann werden alle Beine kräftig. Mit nur einer
  Richtung wird dick, was diese Kraft trägt, und der Rest bleibt dünn.
- **Symmetrie:** geht in jeder Richtung, in der die Lager selbst spiegelgleich liegen.
- **„Verzweigte Streben“:** Mit Häkchen wachsen mehrere schlanke Streben, die sich wie Finger verzweigen. Das sieht
  organischer aus, gibt bei gleichem Gewicht aber mehr nach. Ohne Häkchen wird das Teil am steifsten.
- Noch zu massiv? Material „Wenig“, dünnere „Wand um die Lager“ und kleinere Strebendicke.
- Feste Lager gelten als starr. Bei einer echten Schwinge dreht sich das Teil im Rahmenlager, und das
  Federbein hält dagegen: Dessen Aufnahme gehört deshalb als weiteres festes Lager dazu.

## Gitter

Körper anklicken, Gitter, Haut und Verstärkung einstellen. Die Vorschau schneidet das Bauteil auf.

- Bei geschlossener Haut bleibt die Außenform genau wie im Original.
- Harzdruck und Pulver: in geschlossener Haut bleibt Material gefangen, also Flächen offen lassen.

## Gut zu wissen

- Das Ergebnis ist ein Netz: gut zum Drucken, aber nicht mehr parametrisch. Nach einer Änderung am
  Original neu rechnen.
- „In Volumenkörper umwandeln“ geht bis 200.000 Dreiecke und dauert.
