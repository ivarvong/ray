# grade.py IN OUT: the last step of the front page's picture. Contrast, gold a little more golden, blue a
# little cleaner, darker corners: every pixel by its own color and place alone.
import sys, numpy as np
from PIL import Image
a = np.asarray(Image.open(sys.argv[1]).convert('RGB')).astype(np.float32) / 255
x = np.where(a <= .04045, a / 12.92, ((a + .055) / 1.055) ** 2.4)
H, W, _ = x.shape
Y = x @ np.array([.2126, .7152, .0722], np.float32)
tint = (x[..., 0] - x[..., 2]) / (Y + 1e-3) * 1.6
green = np.clip((x[..., 1] - x[..., 0]) / (Y + 1e-3) * 4, 0, 1)
warm = np.clip(tint, 0, 1)[..., None]
gold = warm * (1 - green[..., None])
cold = np.clip(-tint, 0, 1)[..., None]
x = x * (1 + gold * np.array([.12, .0, -.20], np.float32) + cold * np.array([-.07, 0, .06], np.float32))
piv, con = .20, 1.12 - .16 * warm[..., 0]
Yn = piv * (Y / piv + 1e-6) ** con
Yn = np.where(Yn > .7, .7 + .3 * (1 - np.exp(-(Yn - .7) / .3)), Yn)
x *= (Yn / (Y + 1e-6))[..., None]
Yn = Yn[..., None]
x = np.clip(Yn + (x - Yn) * 1.12, 0, 1)
yy, xx = np.mgrid[0:H, 0:W]
u, v = xx / W, yy / H
ease = lambda a, b, t: (lambda q: q * q * (3 - 2 * q))(np.clip((t - a) / (b - a), 0, 1))
# The wall on the right steps back; the slope behind the tree gets more depth, but not what is warm there.
wall = ease(0, .07, u - .635 - .20 * (.58 - v) / .58) * ease(.66, .52, v)
x *= (1 - .34 * wall)[..., None]
slope = ease(.17, .09, np.hypot((u - .485) * 1.0, (v - .72) * .8)) * (1 - warm[..., 0])
L = x @ np.array([.2126, .7152, .0722], np.float32) + 1e-6
x *= (np.minimum(L / .13, 1) ** (.34 * slope))[..., None]
x *= (1 - .42 * np.clip((xx / W - .47) ** 2 / .30 + (yy / H - .60) ** 2 / .55 - .12, 0, 1))[..., None]
s = np.where(x <= .0031308, x * 12.92, 1.055 * np.clip(x, 1e-6, 1) ** (1 / 2.4) - .055)
s += (np.random.default_rng(1).random(s.shape) - .5) / 255
Image.fromarray((np.clip(s, 0, 1) * 255 + .5).astype(np.uint8)).save(sys.argv[2], quality=93)
