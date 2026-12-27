# Formwerk: Generative Design & Lattices for SolidCraft

A SolidCraft plugin for lightweight parts, with three tools:

- **Generative Design:** you give the design space, the fixed faces and the forces. The plugin keeps
  material only where it carries the load (topology optimisation).
- **Connect Bearings:** you only draw the bearings and what is in the way. The plugin builds the part between
  them.
- **Lattice:** replaces the inside of a part with a lattice (gyroid, honeycomb, struts, Voronoi and more),
  with or without a solid skin.

![Generative design: fixed at the screw holes, pulled up by a force, material stays only where it carries the load](docs/formwerk.png)

![You draw the bearings, Formwerk builds the part between them](docs/connect-bearings.png)

![The same bearings connected three times: one solid shape, thick branching struts and thin branching struts](docs/branching.png)

![Stress shown in colour on an optimised plate and on a bracket: blue carries little, red carries most](docs/stress.png)

Everything runs locally inside SolidCraft. Nothing is sent anywhere.

## Install

Needs SolidCraft 0.70 or later. In **Preferences › Plugins** choose **Install plugin…** and pick the zip.
SolidCraft asks you to allow:

- a **folder called "exchange"** (read and write): the result reaches your design through it. Pick an empty
  folder; the plugin overwrites its own `formwerk` files there each time.
- the **file** command group (to insert the mesh), **512 MB of memory** and a larger **fuel** budget. The
  optimisation is a real calculation and needs them.

## Generative Design

1. **Draw the design space:** a solid block with all its holes. More room gives a better shape.
2. Open **Generative Design** and pick the block.
3. **Fixed faces:** for example the inside faces of the screw holes.
4. **Force on face:** pick the face it acts on and enter newtons (10 N is about 1 kg, minus Z is down). Up to four
   forces; the part is designed to carry each one on its own.
5. Choose how much material to keep, press **Compute shape**, then confirm **Insert Result**.

Tips

- The grey lines under the fields tell you what to pick and where the force points. Everything you rarely need is
  folded away under **Symmetry and printing** and **Advanced**; click a heading to open it.
- **Edit Last Shape** opens the dialog again with all settings and picked faces from last time.
- Start with Coarse, then go to Medium or Fine. Medium took 15 seconds to 2 minutes in our tests, depending on
  the part; the very first run is slower.
- Too bulky? Less material and thinner struts. Too delicate? The other way round.
- If the part may also be pushed from the side, add a second force. Otherwise it is weak in that direction.
- **As light as possible:** set **Material** to this and enter the reserve you want, for example 3. The plugin then looks for
  the lightest shape that still has it. It computes several shapes, so it takes longer. If the name says “lightest
  shape at this strut thickness”, only thinner struts can make it lighter. “Lightest
  shape found” means it ran out of time or attempts and an even lighter one may exist. Also in Connect Bearings.
- **Lies on the print bed:** pick the side that lies on the bed. The shape then avoids overhangs steeper than 45 degrees.
  Bores and openings you drew yourself stay as they are.
  Plates with “Same thickness everywhere” are best printed lying flat; then you do not need this choice.
- **Show stress in colour:** also in Connect Bearings. Shows a coloured copy of the shape: blue carries little, red carries most.
  The names of the coloured bodies are the scale in MPa. With several load cases the worst one counts at every spot. The shape
  itself is hidden meanwhile: hide the stress and show the shape before saving or printing. These are guide values.
- **Round and smooth:** struts and transitions become round and sturdy like a bone, and thin walls are avoided. On by
  default; without it, flat outer faces keep their sharp edges. Good for
  links, levers and brackets. Outer edges of the rims around picked faces are rounded slightly too.
- **Same thickness everywhere:** for plates. The shape looks cut out of the plate and holes go all the way through. The
  plugin keeps it constant along the thinnest side of the design space.
- Only part of a face is fixed or loaded? Draw a sketch on it and split the face with it (Split Face).
- Prefer screw holes over a whole wall as fixed faces: every picked face keeps its rim.
- Insert a result before you compute the next one. The exchange folder only holds the latest.

## Please note

**Deflection, stress and reserve are rough guide values, not a strength certificate.** They come from a
coarse cube model with ideally rigid supports. The reserve is the smallest of three: the material itself, the print layers
(plastics count half across the layers) and buckling of thin struts. The name says which one if it is not the material.
Notches, fatigue, heat, creep under constant load and print quality are not included.
Do not use the result for anything safety-relevant without a proper analysis and testing.

- The result is a mesh: good for printing, but no longer parametric. Compute again after changing the original.
- **Convert to solid body** works up to 200,000 triangles and takes a while.
- With a closed skin, resin or powder stays trapped inside. Leave faces open for those processes.
- Small surface marks can remain where struts meet a rim, mostly with a rim below 3 mm or on Coarse.

## Connect Bearings

For parts where you have no design space, for example a motorcycle swingarm.

1. **Draw the bearings:** one solid cylinder per bore, as thick as the hole and as wide as the bearing. They
   become bores with a ring around them.
2. **Draw or insert the obstacle**, for example the wheel. The part grows around it.
3. Open **Connect Bearings** and pick the fixed bearings, the obstacle and the bearing that takes the force.
4. Enter a rough force, choose the amount of material (little, medium, much or grams) and compute.

- **Connecting faces only:** set **Connect** to **Picked faces only** and pick, for example, the two sides of two plates
  that look at each other. The struts grow straight from face to face and nothing is built around the plates. The
  result may be several separate struts, the plates hold them together. **Both** mixes faces and round bearings in
  one part.
- The plugin finds the space around the bearings on its own. If the part spreads too far, set **Room around**.
- A bearing that carries no load is still connected with a strut.
- **Force comes from:** pick "All directions" for brackets, then every leg becomes strong. With a single direction
  only the legs that carry it get thick.
- **Symmetry** works in every direction in which the bearings themselves are mirrored.
- **Branching struts:** tick it and the part grows several slim struts that branch like fingers. It looks more
  organic, but gives more under load at the same weight. Leave it off for the stiffest shape.
- Still too bulky? Use little material, a thinner wall around the bearings and thinner struts.
- Fixed bearings are treated as rigid. A real swingarm turns in its frame bearing and the shock absorber holds
  it, so add the shock mount as another fixed bearing.

## Lattice

Pick a body, then set lattice, skin and reinforcement. The preview cuts the part open so you can look inside.
With a closed skin the outside stays exactly as in the original.

## Install from GitHub

In **Preferences › Plugins** choose **Install from URL…** and paste the address of this repository.

## Build

Needs Rust with the `wasm32-unknown-unknown` target, `wasm-tools`, Python 3 and SolidCraft (Windows).
Run `bauen.cmd`: it runs the tests and writes the English package to `dist/englisch/formwerk.zip` and the
German one to `dist/formwerk.zip`. Source comments and parameter names are in German.

Built together with Claude (Anthropic). MIT licence.
