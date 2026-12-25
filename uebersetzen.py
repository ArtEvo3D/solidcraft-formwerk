"""Erzeugt englisch/paket/ (plugin.json, Icons, Anleitung) aus dem deutschen Paket."""
import json, pathlib, re, shutil, sys
W = json.loads(pathlib.Path('englisch/texte.json').read_text(encoding='utf8'))
TEXT = ('title', 'description', 'x-solidcraft-section', 'x-solidcraft-submit-label')
fehlt, benutzt = [], set()
def um(o, schluessel=''):
    if isinstance(o, dict): return {k: um(v, k) for k, v in o.items()}
    if isinstance(o, list): return [um(x) for x in o]
    if isinstance(o, str) and schluessel in TEXT:
        if m := re.fullmatch(r'Kraft (?:(\d) )?([XYZ]) \(N\)', o): return f"Force {m[1] + ' ' if m[1] else ''}{m[2]} (N)"
        if m := re.fullmatch(r'Kraft (\d) greift hier an', o): return f'Force {m[1]} acts here'
        if m := re.fullmatch(r'Kraft (\d) an Lager', o): return f'Force {m[1]} on bearing'
        if o not in W: fehlt.append(o); return o
        benutzt.add(o); return W[o]
    return o
m = um(json.loads(pathlib.Path('package/plugin.json').read_text(encoding='utf8')))
m['runtime']['permissions']['files'][0]['name'] = 'exchange'
ziel = pathlib.Path('englisch/paket'); ziel.mkdir(parents=True, exist_ok=True)
(ziel / 'plugin.json').write_text(json.dumps(m, ensure_ascii=False, indent=1), encoding='utf8', newline='\n')
(ziel / 'icons').mkdir(exist_ok=True)
for f in pathlib.Path('package/icons').glob('*.svg'): shutil.copy(f, ziel / 'icons')
shutil.copy('package/LICENSE', ziel); shutil.copy('englisch/README.md', ziel)
if fehlt or set(W) - benutzt: sys.exit(f'Ohne Uebersetzung: {fehlt}\nUnbenutzt: {set(W) - benutzt}')
