# Recoloring-Algorithmen, besonders für Schwarz-Weiß

Stand: gelesen gegen `docs/RECOLOR.md` und `crates/vpaint-core/src/recolor.rs`. Kein Code, kein Commit.
vkpaint ist GPL-2.0-or-later. Formeln dürfen nachimplementiert werden. Paper-Code, Modellgewichte und GPL-fremde Snippets nicht kopieren.

## Kurzfassung

Der bestehende Recolor-Pinsel (Shortcut R) ersetzt Pixel, deren RGBA dem gesampelten Ziel in der maximalen Kanaldistanz nahe ist. Auf einem echten Graustufenbild haben fast alle Pixel Chroma nahe null und unterscheiden sich nur in der Luminanz. Ein Klick auf Mittelgrau trifft deshalb entweder fast nichts oder, bei hoher Toleranz, einen Luminanzstreifen, und die Ersatzfarbe wird als RGB-Lerp draufgelegt. Das färbt nicht „die Jacke“, sondern einen Helligkeitsbereich, oft mit Banding und ohne stabile Tönung.

Für Schwarz-Weiß ist der erste sinnvolle Schritt kein neues Netz, sondern ein **Luminanz-Mapping**: L bleibt, eine Rampe oder ein Duoton setzt Chroma. Das passt zu den vorhandenen Effekten Colorize, Duotone und Split-Ton und zu einer 3D-LUT auf der GPU. Danach ein **selektiver Hue/Chroma-Pinsel in OkLCh**, der Grau nicht über RGB-Toleranz sucht. Globale Farbübertragung und Paletten-Recolor sind die nächste Stufe. Scribble-Colorization (Levin 2004) ist der richtige interaktive Mittelweg. Tiefe Netze (Zhang 2016, DeOldify, DDColor, ColTran) sind optional und offline nur als nicht gelinkter Prozess, mit Lizenz und Modellgröße vor dem Einbau.

## 1. Was „Recolor“ heißen kann

| Klasse | Eingabe | Was sich ändert | Typisches Ergebnis |
|---|---|---|---|
| Hue/Saturation-Ersatz | farbiges Pixel | H, S, manchmal L | T-Shirt von Rot nach Blau, Luminanz bleibt |
| Selektiv | Maske oder Toleranz | nur Treffer | lokaler Pinsel, wie vkpaint Recolor |
| Globaler Transfer | Referenzbild | Verteilung der Farbe | Foto bekommt die Stimmung eines anderen |
| Paletten-Mapping | kleine Palette | benannte Farben | Chang et al. 2015 |
| Gray-to-color | nur L | erfundene Chroma | Colorization, nicht Ersatz |
| Stil / Duoton | L → Rampe | ganze Fläche getönt | Sepia, Split-Ton, Cyanotype |

**Schwarz-Weiß recoloring** ist mehrdeutig:

1. **Tönen:** Luminanz bleibt, eine Farbe wird aufgeprägt (Sepia, Duoton, Gradient Map). Deterministisch, kein Raten.
2. **Selektiv färben:** der Nutzer sagt, welcher Grauwert oder welche Region welche Farbe bekommt (Pinsel, Scribble, Rampe mit Stops).
3. **Colorization:** das Verfahren erfindet plausible Farben (Himmel blau, Haut hautfarben). Das ist Schätzen, nicht Ersetzen.

Ein klassischer RGB-Toleranz-Recolor kann (1) und (3) nicht. Er kann (2) nur schlecht, weil Grau keine Hue hat.

### Warum RGB-Toleranz auf Grau versagt

vkpaint matcht `max(|ΔR|,|ΔG|,|ΔB|,|ΔA|) ≤ tolerance` und lerpt RGB zur Ersatzfarbe. Alpha bleibt.

Ein graues Pixel ist `(Y, Y, Y)`. Die Distanz zu einem anderen Grau `(Y+d, Y+d, Y+d)` ist `d`, unabhängig von der gewünschten Farbe. Die Ersatzfarbe `(R, G, B)` hat selbst eine Distanz zu Grau von etwa `max(|R-Y|,|G-Y|,|B-Y|)`. Folgen:

- Toleranz 0 trifft nur exakt das gesampelte Grau. Ein Foto hat durch JPEG und Rauschen kaum exakte Duplikate.
- Hohe Toleranz trifft einen Streifen ähnlicher Helligkeit, auch Schatten und Kanten, die der Nutzer nicht meinte.
- Der Lerp mischt die neue Farbe mit dem alten Grau. Bei halber Coverage wird aus reinem Blau ein blasses Blau, die Luminanz wandert, und benachbarte Graustufen bekommen unterschiedliche Mischungen. Das bandet.
- In LCh/OkLCh ist die Chroma dieser Pixel ≈ 0. Hue ist dort undefiniert oder numerisch rauschig. Ein Hue-Shift auf Chroma 0 ist eine No-Op. Wer nur Hue dreht, sieht auf Schwarz-Weiß nichts.

„Weird“ ist also kein Bug der UI, sondern die falsche Metrik: RGB-Abstand misst Helligkeit, nicht Objektfarbe, und auf der Grauachse gibt es keine Objektfarbe.

## 2. Klassische Farbräume und Verfahren

Verarbeitung nie dauerhaft in 8-bit-sRGB-Codewerten, wenn die Formel nichtlinear ist. Für vkpaint: 8-bit bleibt das Speicherformat, die Rechnung läuft in f32, am Ende runden und clippen. Alpha byte-identisch kopieren, wie der jetzige Recolor.

### Räume

| Raum | Gut für | Schlecht für |
|---|---|---|
| sRGB | Speichern, Anzeige | Abstände, Mischen |
| linear sRGB | Licht mischen, Blur | Hue |
| HSV/HSL | einfache UI | Luminanz (Gelb wirkt heller als Blau bei gleichem V) |
| CIE Lab / LCh | ΔE, ältere Tools | Hue-Krümmung bei Blau, teuer |
| OkLab / OkLCh | Hue-stabile Rampen, GPU-freundlich | nicht dasselbe wie CIE Lab |

OkLab (Ottosson, 2020, [bottosson.github.io/posts/oklab](https://bottosson.github.io/posts/oklab/)): lineares sRGB → LMS → Kubikwurzel → Gegnerfarben `L, a, b`. OkLCh ist dann `C = hypot(a, b)`, `h = atan2(b, a)`. Auf der Grauachse ist `C = 0` und `h` darf nicht gelesen werden.

### Hue/Chroma-Ersatz

Für Pixel mit `C > c_min` (z. B. 0.02 in OkLCh):

```text
h' = h + Δh          oder h' = h_target, wenn |h - h_target| < Breite
C' = clamp(C * s + c_add, 0, C_max)
L' = L               # Luminanz halten
```

Pixel mit `C ≤ c_min` überspringen oder in einen eigenen Tint-Modus schieben. Sonst färbt der Pinsel Kantenrauschen und lässt die Fläche grau.

Gamut: OkLCh-Punkte liegen oft außerhalb sRGB. Chroma so lange senken, bis `rgb` in `[0,1]` liegt, Hue und L halten. Hartes Clippen von RGB verschiebt Hue Richtung Ecke (Rot/Grün/Blau).

### Gradient Map / LUT / Duoton

Eine 1D-LUT `L → RGB`, 256 Einträge, reicht für Sepia, Duoton, Tritone und jede Rampe:

```text
t = L / 100          # oder Rec.601-Luma / 255
rgb = mix(c0, c1, t) # oder stückweise zwischen Stops
```

vkpaint hat schon Colorize, Duotone und Split-Ton. Eine echte Gradient-Map ist die Verallgemeinerung: der Nutzer setzt Stops, die LUT wird einmal gebaut, die GPU macht einen Lookup. Das ist der richtige Schwarz-Weiß-Recolor.

Split-Toning färbt Schatten und Lichter getrennt und lässt Mitten neutral. Das ist eine zweistoppige Rampe mit weichem Übergang, kein Ersatz für selektive Farbe.

### Kurven, Color Balance, Blend

- Per-Kanal-Kurven verschieben Grau von der Diagonalen und erzeugen Farbe. Das ist mächtig und unintuitiv; als Expertenpfad behalten.
- Color Balance addiert Gegnerfarben in Schatten/Mitten/Lichtern. Auf Grau funktioniert das, weil es nicht nach Hue sucht.
- Blend-Modi (Color, Hue, Saturation, Luminosity) sind die Photoshop-Semantik: „Color“ ersetzt Chroma/Hue und behält Luminanz der unteren Ebene. vkpaint hat inzwischen 21 Blend-Modi inklusive Hue, Saturation, Color und Luminosity; die HSL-Modi sind also vorhanden und können als nicht-destruktive Variante einer Füllebene dienen.

### Histogramm und Transfer

Reinhard et al., *Color Transfer between Images*, IEEE CG&A 2001 ([DOI 10.1109/38.946629](https://doi.org/10.1109/38.946629)): Mittel und Standardabweichung in einem Gegnerfarbraum angleichen.

```text
c' = (c - μ_target) / σ_target * σ_source + μ_source
```

Billig, eine Zeile pro Kanal, aber globale Statistik. Zwei verschiedene Objekte mit ähnlichem Mittel werden gleich verschoben. Auf reinem Grau ist `σ` der Chromakanäle ≈ 0, die Division ist instabil. Vorher einen Epsilon-Floor setzen oder den Transfer nur anwenden, wenn die Quelle Chroma hat. Sonst explodiert das Rauschen.

Optimal Transport / Wasserstein auf Farbwolken ist die saubere Verallgemeinerung (1D pro Kanal ist ein sortiertes Histogramm-Matching). Für 8-bit und eine Ebene reicht 1D-Matching in OkLab-a und -b. 3D-OT ist für einen Pinsel zu schwer, für einen Effekt auf 2K noch machbar, aber nicht der erste Schritt.

Chang, Fried, Liu, DiVerdi, Finkelstein, *Palette-based Photo Recoloring*, SIGGRAPH 2015 ([DOI 10.1145/2766978](https://doi.org/10.1145/2766978)): aus dem Bild eine kleine Palette, der Nutzer zieht einen Eintrag, die Farben werden als weiche Linearkombination der Paletteneinträge neu gemischt, Luminanz bleibt. Auf Grau kollabiert die Palette auf eine Graustufe. Dann ist es wieder eine Rampe, keine Objektpalette. Für farbige Fotos ist das der beste „nicht-KI“-Recolor, den ein Editor anbieten kann.

## 3. Was auf Schwarz-Weiß tatsächlich funktioniert

Reihenfolge nach Nutzen für vkpaint:

1. **Luma → Rampe.** Rec.601 oder OkLab-L auf eine vom Nutzer gesetzte Kurve. Schwarz und Weiß bleiben an den Endstops, Mitten bekommen die Farbe. Kein Raten, kein Netz, eine 256-LUT, GPU-Lookup. Das ist Duoton mit mehr als zwei Stops.
2. **Luminanz halten, Chroma setzen.** `L' = L`, `C' = amount * C_color`, `h' = h_color`. Das ist ein sauberer Tint. Reines Schwarz (`L = 0`) und reines Weiß (`L = 1`) nicht sättigen, sonst wird Schwarz bunt und verliert die Zeichnung. Ein Knee unter `L < 0.04` und über `L > 0.96` auf `C = 0` zwingen.
3. **Mehrstop-Rampe.** Schatten / Mitten / Lichter getrennt, wie Split-Ton, aber mit frei setzbaren Stops. Lineart und Tusche brauchen oft nur zwei Farben plus Papierweiß.
4. **Chroma-Rauschen.** Ein winziges, seed-festes Rauschen auf `a, b` verhindert, dass eine flache Fläche in 8 bit zu einer einzigen Farbe quantisiert. Nur als Option, Default aus. Seed muss in den Undo, sonst ändert Wiederholen das Bild.
5. **Lokaler Kontrast vor dem Tint.** Ein leichter Unsharp auf L, dann Rampe. Hilft bei flauen Scans. Gibt es als Schärfen schon; nicht in den Recolor mischen, sondern davor anbieten.

Was nicht funktioniert: Hue drehen, RGB-Toleranz auf ein graues Ziel, Reinhard ohne Chroma-Floor, und „Colorize“ das nur Sättigung addiert ohne dem Nutzer die Hue zu geben.

## 4. Interaktiv, ohne Netz

Levin, Lischinski, Weiss, *Colorization Using Optimization*, SIGGRAPH 2004 ([DOI 10.1145/1015706.1015780](https://doi.org/10.1145/1015706.1015780)): der Nutzer setzt farbige Striche. Benachbarte Pixel mit ähnlicher Intensität sollen ähnliche Chrominanz bekommen. Das ist ein dünnes lineares System auf U und V (oder OkLab a und b), Y bleibt das Original.

```text
J(U) = Σ_r ( U(r) - Σ_{s∈N(r)} w_rs U(s) )²
w_rs ∝ exp( -(Y(r)-Y(s))² / 2σ² )
```

Markierte Pixel sind fest. Der Rest minimiert den Unterschied zu den Nachbarn, gewichtet mit der Helligkeitsähnlichkeit. Kanten stoppen die Farbe, glatte Flächen füllen sich.

Kosten: ein Sparse-Solve pro Chromakanal. Für 1 Megapixel auf der CPU einige hundert Millisekunden bis wenige Sekunden, je nach Solver. Für eine Vorschau auf 256 px, wie die bestehenden Effekt-Thumbnails, ist es interaktiv. UI: der jetzige Recolor-Pinsel setzt die Constraints, ein Button „Propagate“ löst das System, ein Undo-Schritt. Kein Modell, keine Lizenzfalle, solange der Solver eigen ist (kein kopierter MATLAB-Code aus dem Paper).

Das ist der richtige Weg, wenn der Nutzer eine Schwarz-Weiß-Zeichnung *selektiv* färben will und eine globale Rampe zu grob ist.

## 5. Netze: was offline taugt und was nicht

| Verfahren | Idee | Größe / Laufzeit (Größenordnung) | Lizenz, soweit publiziert | Für vkpaint |
|---|---|---|---|---|
| Zhang, Isola, Efros, *Colorful Image Colorization*, ECCV 2016 ([richzhang.github.io/colorization](https://richzhang.github.io/colorization/)) | CNN sagt eine Farbverteilung, nicht ein einziges RGB | Klassifikationsnetz, GPU sinnvoll, CPU langsam | Paper-Code prüfen vor jedem Vendoring; nicht annehmen, dass Gewichte GPL sind | optional, nicht Kern |
| DeOldify ([github.com/jantic/DeOldify](https://github.com/jantic/DeOldify)) | GAN, Foto und Video | Gewichte hunderte MB; Video-Generator in Berichten ~870 MB | Code und eigene Gewichte werden als MIT genannt | nicht linken; externer Prozess nur nach expliziter Nutzerwahl |
| ColTran, Kumar, Weissenborn, Kalchbrenner, Google, 2021 | Autoregressiver Transformer | langsam, groß | Apache-2.0 im google-research-Tree | zu schwer für einen Pinsel |
| DDColor, Kang et al. ([github.com/piddnad/DDColor](https://github.com/piddnad/DDColor), [arXiv:2212.11613](https://arxiv.org/abs/2212.11613)) | Dual Decoder, farbige Query | Tiny-Gewichte in Berichten ~200 MB | Apache-2.0 auf Code und Hugging-Face-Karte genannt | einziger realistischer Offline-Kandidat, aber nicht im Prozess linken |
| InstColorization, Su et al., 2020 | Instanzboxen steuern die Farbe | braucht Detektor | separat prüfen | UI-Last zu hoch |
| BigColor, Kim et al., 2022 | GAN, hohe Auflösung | groß | separat prüfen | nicht für v1 |
| DeepRemaster, Iizuka und Simo-Serra | Video, Referenzbilder | Referenz nötig, schwer | separat prüfen | falsches Produkt |

Keines dieser Netze weiß, welche Farbe der Nutzer meint. Sie raten aus ImageNet-Statistik. Lineart, UI-Flächen, Logos und Flaggen werden falsch. Hauttöne sind ein bekannter Bias. Ein Desktop-Editor, der ohne Nachfrage Gewichte lädt, verletzt die Offline-Erwartung.

GPL-Hinweis: ein Apache- oder MIT-Binary als optionaler Subprozess ist möglich, wenn es nicht statisch in den GPL-Editor gelinkt wird und der Nutzer es selbst startet. Gewichte sind oft ein anderes Werk als der Code. Vor einem Einbau die Modellkarte lesen, nicht diese Tabelle als Freigabe nehmen. Kein Netz in die Default-Installation.

## 6. Qualität prüfen

Metrik nur dort, wo eine Referenz existiert. Colorization hat keine eindeutige Wahrheit.

- **CIEDE2000** (`ΔE00`) für kleine Unterschiede auf farbigen Paaren. Für „ist der Tint noch der Tint“ reicht oft `ΔE76` in OkLab, das billiger ist und für UI-Rampen reicht.
- **Luminanz:** `mean(|L_out - L_in|)` muss bei Tint und Rampe nahe 0 sein. Das ist der Test, den RGB-Lerp nicht besteht.
- **Chroma:** auf einer grauen Fläche soll `C` nach dem Tint in einem engen Band liegen, nicht fleckig.
- **SSIM** auf L, nicht auf RGB. RGB-SSIM bestraft gewollte Farbe.

Testbilder, die der bestehende Recolor nicht abdeckt:

| Klasse | Erwartung |
|---|---|
| Reines Grau, 0–255 Rampe | Rampe glatt, keine Hue-Sprünge, Schwarz/Weiß entsättigt |
| Tusche / Line Art | Papier bleibt hell, Linie bleibt dunkel, Farbe sitzt in der Fläche |
| Foto, bereits grau | Tint ändert nicht die Zeichnung; Transfer ohne Chroma-Floor bleibt endlich |
| Alpha | RGB ändert sich nur wo gewollt, Alpha byte-gleich |
| JPEG-Blöcke | Toleranz in Luma, nicht in RGB, sonst färbt das Rauschen |
| Flache UI-Farbe | exakter Treffer auch bei Toleranz 0 |
| Haut, Flaggen | kein Default-Netz, das hier rät |
| Reines Schwarz und Weiß | `C` bleibt 0 |

Barrierefreiheit: eine Rampe, die nur durch Rot/Grün unterscheidet, ist für viele Nutzer unsichtbar. Die UI soll Luminanz-Abstand der Stops zeigen, nicht nur den Farbkreis.

## 7. Einbau in vkpaint

Vorhanden und wiederverwenden:

- Recolor-Pinsel: Auswahl, Coverage, Alpha-Vertrag, ein History-Schritt, Dirty-Rect. Die Metrik tauschen, nicht die Geste.
- Effekte Colorize, Duotone, Split-Ton, Curves, Color Balance, Hue/Saturation: gleiche Dialog- und Preview-Schiene (CPU-Thumbnail, Maske, Undo).
- PNG-ICC → sRGB beim Import. Recolor arbeitet danach in sRGB, nicht im Kamera-Profil.
- GPU-Compute für punktweise Effekte. Eine 256³-LUT oder eine 1D-LUT passt in einen bestehenden Punktshader. Unbekannte `mode_id` sind Identität; neue Modi brauchen einen Shader oder den CPU-Pfad, den Line Art schon benutzt.

Nicht vermischen: der Pinsel bleibt lokal und undo-bar pro Strich. Die Rampe ist ein Effekt auf die Ebene. Levin ist ein dritter Modus, „Propagate“, weil er die ganze Ebene löst und nicht in den Strich gehört.

8 bit nur am Rand. Innen OkLab-f32. LUT einmal pro Paramteränderung bauen, nicht pro Pixel. Vorschau auf ≤ 256 px, wie die anderen Effekte. Selection maskiert das Ergebnis, nicht die Statistik: ein Transfer, der nur auf der Auswahl rechnet, darf die Momente nicht über die ganze Ebene bilden.

## 8. Reihenfolge

| Rang | Was | UI | Warum zuerst |
|---|---|---|---|
| 1 | Gradient Map / erweiterter Duoton | Stops, Luma-Kurve, Vorschau, „Schwarz/Weiß neutral“ | löst Schwarz-Weiß ohne Raten |
| 2 | OkLCh-Tint auf die aktive Ebene | Hue, Chroma, Knee an Schwarz/Weiß | eine Geste, L bleibt |
| 3 | Recolor-Pinsel: Modus „Luma“ neben „RGB“ | Toleranz in L, Ersatzfarbe als Tint, nicht als RGB-Lerp | die jetzige Geste wird auf Grau benutzbar |
| 4 | Paletten-Recolor für farbige Bilder | 5 Farben, ziehen, L halten | Chang-Idee, eigene RBF, kein Paper-Code |
| 5 | Levin-Propagate | Striche sind Constraints, Button löst | selektive Zeichnung |
| 6 | Reinhard nur mit Chroma-Floor und Referenzbild | „Stimmung von Bild“ | leicht falsch, deshalb spät |
| 7 | Optionales DDColor/DeOldify als externer Prozess | explizit, offline, Gewicht vom Nutzer | nicht im Kern, nicht im Default |

Nicht bauen: Hue-only auf Grau, RGB-Toleranz als einzigen Grau-Modus, automatisches Nachladen von Gewichten, ein Netz als Ersatz für die Rampe, CMYK-Separation in diesem Werkzeug.

## Empfehlung

Zwei Pfade, eine Metrik. **Effekt:** Luminanz → Rampe in OkLab, LUT, GPU-Lookup, Alpha unangetastet. **Pinsel:** wenn das Ziel Chroma unter einer Schwelle hat, Toleranz auf L und Ersatz als Tint mit festem L; sonst der bisherige Treffer, aber der Lerp in OkLCh statt in RGB, damit die Helligkeit nicht wandert. Levin später, Netz nie still.

Damit wird aus „Farbe ersetzen“ auf Schwarz-Weiß ein Werkzeug, das die Zeichnung lässt und nur die Farbe setzt. Das ist das, was der Nutzer meint, wenn ein graues Bild bunt werden soll, ohne dass der Editor die Farben erfindet.
