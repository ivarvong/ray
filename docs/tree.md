# The tree

![The tree](christmas-tree.jpg)

A lit Christmas tree in deep powder on the Moon, an astronaut looking up at it, and a ring 1.5 km across, half buried in the canyon behind them. Rendered by Ray at 2560 by 1440, 240 samples a pixel, in about 13 core hours. This copy is 1920 by 1080.

- **All of it is code.** No models, no textures, no image generator. Tree, snow, ring, astronaut and the Earth's clouds are worked out by a program, so nothing in it is a map of a real place, and the continents are invented.
- **What is not to scale:** the Earth is 2.2 times as large as it looks from the Moon. The Sun has about a tenth of its real brightness, and the light of the Earth and the stars is far too strong, so that snow in the shade shows.
- **After tracing:** light noise removal, and a lens step that adds the glow around the lamps. Then, outside Ray, a grade for color and contrast.

[scenes/moon-tree](../scenes/moon-tree/README.md) says how to make it: two commands, and under ten minutes for a small one.
