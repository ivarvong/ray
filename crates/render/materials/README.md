# Materials

Every material is a file like these. Ours have no powers that yours lack: the code
knows glass, metal, matte, gloss and lacquer as physics, and no material by name.

## Add one
Write `NAME.material.json`. No code changes, nothing to rebuild.
```json
{
  "source": { "from": "who measured it, and where that is written", "licence": "CC0", "how": "measured" },
  "material": { "metal": { "n": { "points": [[380, 1.49], [780, 0.46]] }, "k": { "points": [[380, 1.82], [780, 4.74]] } } }
}
```
`material` holds what a scene's `materials` hold; `render manual` lists every field.
`how` is `measured`, `fitted` or `judged by eye`, and `note` says what is a guess.
Pictures are named from the file. `scenes/materials/brass.material.json` was added
this way.

    render preview my/NAME.material.json      look at it on the standard scene
    render materials                          all there are, and where they are from

## Snow
`snow` is deep snow by what it is made of: density, how fine its grains are, soot, and flat
crystals that flash one by one. Light comes back where it went in, which is right where a
pixel is a millimetre or more. `grain_mm` is how deep its fine grain is and `uneven` how
much grain and crystals differ from place to place, so a shape needs only its hills
(`cargo run --release -p look --example bank` makes a metre of them). Grain and flashes are
of the size of a pixel, so they stay with the snow as the camera moves and even out from
afar. Light does the rest: sun from the side or from ahead, and `bounces` of 40 or so, as
snow keeps next to nothing.

## Use one
| In a scene | Means |
|---|---|
| `"material": "brass"` on an object | as the file has it, if the scene has no `brass` of its own |
| `{ "use": { "name": "brass", "with": { "roughness": 0.2 } } }` | with other numbers |
| `{ "metal": { "kind": "brass", "roughness": 0.2 } }` | its n and k alone; `glass` takes an index this way |
| `{ "plastic": { "kind": "petg", "color": 0.3 } }` | a glossy one in another colour |

The first one found is used: in the scene itself; beside it; in `materials/` there;
in the folders of `RENDER_MATERIALS`; here. `render check SCENE` says which it was.
`render pack SCENE --out DIR` writes the scene with all it uses, ours too, so that
it renders alike anywhere, whatever changes here.

## What is refused
Whatever could give back more light than it gets, with the wavelength where it does:
a colour outside 0 to 1, a metal with n at 0 or k below 0 (some tables write n - ik),
glass that is not from 1 to 4 or that adds light on the way. And tables that miss
what eyes see, 400 to 700 nm, as those in micrometres do.

## In code
`Stage::read` puts the numbers in place of every name, so `stage.scene` holds none
and an engine never looks one up. `stage.used` says where each came from.
