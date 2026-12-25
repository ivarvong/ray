# What is borrowed, from whom, on what terms

The code in this repository is under the MIT license in [LICENSE](LICENSE), except for what is listed here. No package from outside is used: `Cargo.lock` names only the crates in this folder.

## Code

| What | Where | From | Terms |
|---|---|---|---|
| Sine, cosine, exponential, logarithm, power and the like in 64 bits | `crates/maths/src/msun` | rust-lang/libm, a port of musl and FreeBSD msun | MIT, with the notices of Sun Microsystems and others kept in the files; all of it in `crates/maths/LICENSE` |
| Polynomial coefficients of a few 32-bit functions | `crates/kernel/src/math.rs`, `crates/shader/maths/lib.rs` | Cephes, by Stephen L. Moshier | its readme on netlib: "copyrighted by the author", and "may be used freely but it comes with no support or guarantee" |

## Measured numbers

| What | Where | From | Terms |
|---|---|---|---|
| Silver, gold, copper (Johnson & Christy 1972); chromium, iron, nickel, titanium (Johnson & Christy 1974); aluminium (Rakic 1995) | `crates/look/data/{ag,au,cu,cr,fe,ni,ti,al}.csv`, `crates/render/materials` | refractiveindex.info, M. N. Polyanskiy, Sci. Data 11, 94 (2024) | CC0 1.0 |
| Brass (Querry 1985) | `scenes/materials/brass.material.json` | refractiveindex.info | CC0 1.0 |
| Glasses N-BK7, F2, N-SF11 (Schott catalogue 2017-01-20) | `crates/look/src/optics.rs`, `crates/render/materials` | refractiveindex.info | CC0 1.0 |
| Fused silica (Malitson 1965), diamond (Peter 1923) | the same | coefficients printed in the papers | published constants |
| Response of a Canon EOS 5D Mark IV | `crates/look/data/canon_5d_mark_iv.csv` | measured by Wētā Digital, in the Academy Software Foundation's rawtoaces-data; turned from JSON into CSV, the numbers unchanged | Apache-2.0, in `licenses/Apache-2.0.txt` |
| CIE 1931 2 degree observer and illuminant D65 | `crates/look/data/cie_1931_2deg.csv`, `crates/look/data/d65.csv`, `crates/spectra/src/cie.rs` | the CIE's standard tables (ISO/CIE 11664-1 and 11664-2; doi:10.25039/CIE.DS.xvudnb9b), taken from the Python package `colour` | the package is BSD-3-Clause, in `licenses/colour-science-BSD-3-Clause.txt`. The CIE states a copyright of its own on its datasets. These three files are not offered under this repository's MIT license |
| Double Gauss lens | `crates/look/src/lens.rs` | Tronnier, US patent 2,673,491 (1954, expired), as printed in Kolb, Mitchell & Hanrahan 1995 | published constants |

The shine of the plastics in `crates/render/materials` is judged by eye; each file says so.

## The picture on the front page

`docs/moon-tree.jpg` was made with these. The files themselves are not in this repository.

| What | From | Credit |
|---|---|---|
| Heights that the mountains start from | LROC NAC digital terrain model NAC_DTM_APOLLO17, 5 m a pixel, through NASA's [Moon Trek](https://trek.nasa.gov/moon/); in the public domain | NASA/GSFC/Arizona State University, where the LROC team was then; it is now at Intuitive Machines |
| Clouds and seas of the Earth | VIIRS on Suomi NPP, corrected reflectance in true color, September 7, 2017 | We acknowledge the use of imagery provided by services from NASA's Global Imagery Browse Services (GIBS), part of NASA's Earth Science Data and Information System (ESDIS) |
| What is land and what is sea | Blue Marble Next Generation, September 2004 | NASA Earth Observatory (Reto Stöckli) |

Used under NASA's [guidelines for images and media](https://www.nasa.gov/nasa-brand-center/images-and-media/). NASA does not endorse this project.

## Pictures to compare with

`crates/proof/refs` holds block averages of images that we rendered with [Mitsuba 3](https://github.com/mitsuba-renderer/mitsuba3) (BSD-3-Clause) from our own scenes, and answers from a slow tracer in `crates/proof`. No code, scene or image file of Mitsuba is in this repository. `crates/proof/mitsuba` holds the scripts that made them. All scenes and shaders are our own.

## Methods

Written from the papers, not from their code:

| Method | Where | Paper |
|---|---|---|
| Hero wavelengths | `crates/spectra` | Wilkie et al. 2014 |
| Owen-scrambled Sobol points | `crates/spectra` | Laine & Karras 2011, with constants by N. Vegdahl; second dimension after Ahmed 2024 |
| Multiple importance sampling | `crates/trace` | Veach & Guibas 1995 |
| Light kept where it lands | `crates/trace/src/near.rs` | photon mapping, Jensen 1996 |
| Luck spread over nudged paths | `crates/trace/src/spread.rs` | energy redistribution, Cline, Talbot & Egbert 2005; path space nudges by the rule of Metropolis, Veach & Guibas 1997 |
| Microfacets, visible normals, energy put back | `crates/look/src/ggx.rs` | Walter et al. 2007; Dupuy & Benyoub 2023; Kulla & Conty 2017 |
| Metal under a clear coat | `crates/look/src/coat.rs`, `crates/gpu/src/shade/lacquer.rs` | Guo, Hašan & Zhao 2018 |
| Oklab | `crates/look/src/sensor.rs` | Ottosson 2020 |
| Light in thin air near the horizon | `crates/shader/shaders/air.rs` | Schüler 2012 |
| Boxes that rounding cannot miss | `crates/gpu/src/shade/walk.rs` | Ize 2013 |
| A sum rounded to odd | `crates/kernel/src/{simd.h,spirv.rs}` | Boldo & Melquiond 2008 |
| Spectra from colors | `crates/look/src/color.rs` | Jakob & Hanika 2019 |
| Frame around a normal | `crates/look/src/math.rs` | Duff et al. 2017 |
| Lens traced glass by glass | `crates/look/src/lens.rs` | Kolb, Mitchell & Hanrahan 1995 |
| Noise removal | `crates/look/src/denoise.rs` | Buades et al. 2005; Rousselle, Knaus & Zwicker 2012; the choice of strength by its own noise, Stein 1981 |
| Aiming at skies | `crates/shader/src/sky.rs` | Karlík et al. 2019 |
| Shapes from distances | `crates/shader/src/sculpt.rs` | dual contouring, Ju et al. 2002 |
