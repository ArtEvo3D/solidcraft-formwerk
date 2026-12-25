"""Zeichnet die Icons. SolidCraft uebernimmt fill/stroke nur direkt an jeder Form, nicht vom <svg>."""
import math, json
HELL, DUNKEL, BLAU, TIEF = '#e2e8ef', '#34465b', '#328bd3', '#236ead'
def pfad(d, fill='none', stroke=None, w=0):
    return f'<path d="{d}" fill="{fill}"' + (f' stroke="{stroke}" stroke-width="{w}"' if stroke else '') + '/>'
def kreis(x, y, r, f): return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{f}"/>'
def strebe(x1, y1, x2, y2, w, f):
    l = math.hypot(x2-x1, y2-y1); a, b = -(y2-y1)/l*w/2, (x2-x1)/l*w/2
    p = [(x1+a, y1+b), (x2+a, y2+b), (x2-a, y2-b), (x1-a, y1-b)]
    return pfad('M ' + ' L '.join(f'{x:.2f} {y:.2f}' for x, y in p) + ' Z', f) + kreis(x1, y1, w/2, f) + kreis(x2, y2, w/2, f)
def halter():
    return (pfad('M 22 18 C 22 32 8 38 7 56 L 19 56 C 20 46 26 40 32 40 C 38 40 44 46 45 56 L 57 56 C 56 38 42 32 42 18 Z', BLAU, TIEF, 2)
            + kreis(32, 18, 12, TIEF) + kreis(32, 18, 10, BLAU) + kreis(32, 18, 5.5, DUNKEL) + kreis(32, 18, 4, HELL))
block = pfad('M 5 5 L 59 5 L 59 59 L 5 59 Z', HELL, DUNKEL, 2.5)
def gitter(x, y, s):
    k = [(x + s*i/2, y + s*j/2) for j in range(3) for i in range(3)]
    st = [(0,4),(2,4),(6,4),(8,4),(1,3),(1,5),(3,7),(5,7)]
    return ''.join(strebe(*k[a], *k[b], 4, BLAU) for a, b in st) + ''.join(kreis(*p, 4, TIEF) for p in k)
def pfeil_runter(f):
    return pfad('M 27 4 L 37 4 L 37 22 L 47 22 L 32 38 L 17 22 L 27 22 Z', f, TIEF, 2)
# Stift: rechts unten ueber dem Halter
stift = (pfad('M 34 60 L 37 48 L 53 32 L 62 41 L 46 57 Z', HELL, DUNKEL, 2.5)
         + pfad('M 34 60 L 36 52 L 42 58 Z', DUNKEL) + pfad('M 49 36 L 58 45', 'none', DUNKEL, 2.5))
def verbindung():
    return (kreis(46, 44, 14, DUNKEL) + kreis(46, 44, 11.5, HELL)
            + pfad('M 12 50 C 6 22 26 6 52 12', 'none', TIEF, 11) + pfad('M 12 50 C 6 22 26 6 52 12', 'none', BLAU, 7.5)
            + ''.join(kreis(x, y, 10, TIEF) + kreis(x, y, 8, BLAU) + kreis(x, y, 4.5, DUNKEL) + kreis(x, y, 3, HELL) for x, y in ((12, 50), (52, 12))))
icons = {
    'verbinden': verbindung(),
    'form': block + halter(),
    'wieder': halter() + stift,
    'gitter': block + gitter(14, 14, 36),
    'einfuegen': pfad('M 6 34 L 14 34 L 14 50 L 50 50 L 50 34 L 58 34 L 58 58 L 6 58 Z', HELL, DUNKEL, 2.5) + pfeil_runter(BLAU),
}
for n, s in icons.items():
    open(f'package/icons/{n}.svg', 'w', encoding='utf8', newline='\n').write(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">{s}</svg>\n')
m = json.load(open('package/plugin.json', encoding='utf8'))
for e in m['runtime']['entries']: e['input_schema']['x-solidcraft-icon'] = f"icons/{e['name']}.svg"
json.dump(m, open('package/plugin.json', 'w', encoding='utf8'), ensure_ascii=False, indent=1)
