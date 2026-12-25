# The tree

![The tree](moon-tree.jpg)

Someone far from home put up a Christmas tree under the Earth, on a Moon with snow. Rendered by Ray at 3840 by 2160 with 944 samples a pixel, in about 28 core hours on 17 machines, without noise removal. This copy is 2560 by 1440.

- **From NASA data:** the masses and heights of the mountains, from the height map of Apollo 17's valley, and the Earth, from satellite pictures of September 7, 2017, with the hurricanes of that day. Spurs, rock, small craters and stones are ours, so it is not a view of the real valley. [NOTICES](../NOTICES.md) names the sources.
- **From code alone:** the fir, needle by needle, the astronaut, the rover, the snow and the boot prints. No models or photographs from elsewhere, and no image generator.
- **What is not as in life:** there is no snow on the Moon. The Earth is drawn about three times as wide as it looks from there. The Sun has a tenth of its brightness, so that the tree's own bulbs show, and the light of the Earth is stronger than it is. A hill outside the picture keeps the Sun off the tree.
- **After tracing:** light that only one machine had found was spread over its neighborhood, 0.4% of all light, and lone bright pixels took the value of those around them. Seven small boxes were rendered again after mends in the scene and laid in. A strip of 200 by 15 pixels at the far edge of the plain was evened out by a filter.
- **Graded, outside Ray:** a film curve, a small glow, fine grain, the needles' middle tones a little brighter, and the dim light on the snow a little paler.

**The scene is not here yet.** It needs a snow material and other changes to the engine that come with Ray's next version, and follows with it. [scenes/moon-tree](../scenes/moon-tree/README.md) is an earlier one, with a ring of machinery behind the tree.
