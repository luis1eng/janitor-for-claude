"""Draws the mascot, one pixel per cell. Writes mascot.png, mascot.json and the icons.

Nothing appears out of nowhere: between two animations the mascot stands at the left with the broom or with empty hands.
The first row of the sheet is how it puts the broom away. The others are the animations: how each one starts from there and,
after that, the part that repeats. Backwards, the start is also the way out."""
import json, os
from PIL import Image

W, H, FLOOR = 20, 16, 15
C = {'b': '#4a9fe0', 'l': '#7fc4f5', 's': '#3179b8', 'w': '#ffffff', 'k': '#1c1c1f', 'h': '#a9743f', 'y': '#efbf4a', 'o': '#c98f27',
     'g': '#cdeafd', 'd': '#9aa1ad', 'f': '#f28fb1', 'r': '#d9506a', 'q': '#a83650'}
BODY = ["..b.bb.b..", ".bllbbbbb.", "bblbbbbbbb", "bbbbbbbbbb", "bbbbbbbbbb", "bbbbbbbbbb", "bbbbbbbbbb", "bbbbbbbbbs", ".ssssssss."]


class Frame:
    def __init__(self): self.im = Image.new('RGBA', (W, H)); self.hide = None
    def behind(self, x, draw, top=5):
        """Draws only what a body at x leaves in sight. top=0 also hides what is taller than the body."""
        self.hide, self.top = x, top; draw(self); self.hide = None
    def dot(self, x, y, c):
        if self.hide is not None and (not (0 <= x < W and 0 <= y < H) or (self.hide <= x < self.hide + 10 and y >= self.top)): return
        assert 0 <= x < W and 0 <= y < H, (x, y, c)
        self.im.putpixel((x, y), tuple(bytes.fromhex(C[c][1:])) + (255,))
    def art(self, x, y, rows):
        for j, row in enumerate(rows):
            for i, c in enumerate(row):
                if c != '.': self.dot(x + i, y + j, c)
    def line(self, x0, y0, x1, y1, c):
        n = max(abs(x1 - x0), abs(y1 - y0)) or 1
        for i in range(n + 1): self.dot(round(x0 + (x1 - x0) * i / n), round(y0 + (y1 - y0) * i / n), c)

    def body(self, x=0, up=0, squash=0, look=1, eyes='open', step=0):
        """look: -1 left, 0 front, 1 right. step: 1 or 2 lifts one leg."""
        top = FLOOR - 10 - up + squash
        rows = BODY[:6] + BODY[6 + squash:]
        self.art(x, top, rows)
        for n, lx in enumerate((2, 6)):
            for y in range(top + len(rows), FLOOR + 1 - up - (step == n + 1)): self.art(x + lx, y, ['ss'])
        for ex in (2 + look, 6 + look):
            if eyes == 'open':
                pupil = {-1: 'kw', 0: 'wk' if ex < 5 else 'kw', 1: 'wk'}[look]
                self.art(x + ex, top + 4, [pupil, pupil])
            elif eyes == 'shut': self.art(x + ex, top + 5, ['kk'])
            elif eyes == 'happy': self.art(x + (1 if ex < 5 else 6), top + 4, ['.k.', 'k.k'])
        return top

    def broom(self, top, foot, hand=None, lag=0, lift=0):
        """top: end of the handle; foot: x of the middle of the brush; lag: which way the bristles bend."""
        y = FLOOR - 3 - lift
        self.line(*top, foot, y - 1, 'h')
        self.art(foot - 1, y, ['ooo'])
        self.art(foot - 2, y + 1, ['yyyyy'])
        self.art(foot - 2 + lag, y + 2, ['yyyyy'])
        self.art(foot - 2 + lag, y + 3, ['y.y.y'])
        if hand: self.line(*hand, 'b')

    def lens(self, x, y, eye=None):
        """Round glass, 7x7."""
        self.art(x, y, ['..yyy..', '.ygggy.', 'ygwgggy', 'ygggggy', 'ygggggy', '.ygggy.', '..yyy..'])
        if eye is not None:
            self.art(x + 1, y + 1, ['.www.', 'wwwww', 'wwwww', 'wwwww', '.www.']); self.art(x + 1 + eye, y + 3, ['kk', 'kk'])

    def folder(self, dx):
        self.art(10 + dx, 5, ['ooo.......'] + ['yyyyyyyyyy'] * 9 + ['oooooooooo'])
        for y in (8, 10, 12): self.line(12 + dx, y, 17 + dx, y, 'o')
    def cleaner(self, x, shake=0):
        self.line(x + 11, 5, x + 14, 13, 'd'); self.art(x + 12, 7 + shake, ['rr..', 'rwr.', 'rrrq', '.rrq', '.qq.']); self.art(x + 12, 14, ['.rrrr', 'qqqqq'])
    def fly(self, x, y, shut): self.art(x, y, ['.f.', '.y.', '.f.'] if shut else ['f.f', 'fyf', 'f.f'])
    def sparkle(self, x, y, big):
        self.art(x - 1, y - 1, ['.y.', 'ywy', '.y.'] if big else ['...', '.y.'])
    def bubble(self, x, y): self.art(x, y, ['.l.', 'l.l', '.l.'])


def pull(draw, shifts, x=0):
    """Takes something out from behind its back. draw(frame, shift) paints it that far from its place."""
    out = []
    for i, dx in enumerate(shifts):
        f = Frame(); f.behind(x, lambda f: draw(f, dx), 0); f.body(x, squash=i % 2, look=1); out.append((f, 80))
    return out


def walk(to):
    """From the left to its place, with empty hands."""
    out = []
    for x in range(1, to):
        f = Frame(); f.body(x, look=1, step=1 + x % 2); out.append((f, 80))
    return out


def away():
    """Hides the broom behind its back."""
    out = []
    for i, (top, foot, lift) in enumerate([((12, 2), 11, 1), ((10, 0), 9, 3), ((7, 0), 6, 3), ((6, 1), 6, 2), ((6, 3), 6, 0)]):
        f = Frame()
        if i: f.behind(0, lambda f: f.broom(top, foot, lift=lift))
        else: f.broom(top, foot, lift=lift)
        f.body(0, squash=i % 2, look=1 if i < 2 else 0)
        if not i: f.line(10, 9, 11, 9, 'b')
        out.append((f, 80))
    f = Frame(); f.body(0, look=0); out.append((f, 80))
    return out


def rest():
    out = []
    for ms, sq, eyes, look in [(900, 0, 'open', 1), (700, 1, 'open', 1), (900, 0, 'open', 1), (120, 0, 'shut', 1), (700, 1, 'open', 1), (900, 0, 'open', 0), (700, 1, 'open', -1), (800, 0, 'open', -1), (120, 0, 'shut', 0)]:
        f = Frame(); f.broom((13, 3), 12); f.body(0, squash=sq, look=look, eyes=eyes); f.line(10, 10 + sq, 12, 10 + sq, 'b'); out.append((f, ms))
    return [], out


def sleep():
    """Nods off and wakes up."""
    out = []
    for i in range(9):
        f = Frame(); sq = i % 2; f.broom((13, 3), 12)
        awake = i in (0, 8)
        f.body(0, squash=sq, look=0, eyes='open' if awake else 'shut'); f.line(10, 10 + sq, 12, 10 + sq, 'b')
        if not awake:
            for n in range((i - 1) % 4): f.art([15, 15, 16][n], [10, 5, 0][n], [['ll', 'll'], ['llll', '..l.', '.l..', 'llll'], ['llll', '..l.', '.l..', 'llll']][n])
        out.append((f, 700))
    return [], out


CUP = ['hhhh..', 'rrrrr.', 'rrrr.r', 'qqqqr.']


def coffee():
    """A sip from a steaming cup."""
    out = []
    for i, (up, ms) in enumerate([(0, 500), (0, 500), (0, 500), (2, 160), (4, 900), (2, 160), (0, 500), (0, 500)]):
        f = Frame(); sq = int(i % 2 and not up)
        f.body(1, squash=sq, look=1 if up < 4 else 0, eyes='shut' if up == 4 else 'open')
        x, y = (12, 10 - up // 2) if up < 4 else (10, 8)
        f.art(x, y, CUP)
        f.line(11, 11 if up < 4 else 12, x, y + 3, 'b')
        if up < 4:
            for n in range(3): f.dot(x + 1 + (n + i) % 2, y - 2 - n, 'd')
        out.append((f, ms))
    return pull(lambda f, dx: f.art(12 + dx, 10, CUP), [-9, -5, -2], x=1), out


def wave():
    """Says hello."""
    out = []
    for i, (ms, up) in enumerate([(400, None), (160, 0), (160, 1), (160, 0), (160, 1), (160, 0), (160, 1), (500, None)]):
        f = Frame(); f.body(3, look=0, eyes='open' if up is None else 'happy')
        if up is None: f.line(13, 10, 14, 11, 'b')
        else: f.line(13, 9, 15, 7, 'b'); f.art(15 + up, 4, ['bb', 'bb', 'b.'] if up else ['bb', 'bb', '.b'])
        f.line(2, 10, 1, 11, 'b')
        out.append((f, ms))
    return walk(3), out


def butterfly():
    """Follows a butterfly with its eyes."""
    out = []
    path = [(17, 4), (16, 2), (15, 3), (12, 1), (9, 2), (6, 0), (3, 2), (0, 3), (1, 5), (0, 3), (4, 1), (8, 2), (12, 0), (15, 2), (17, 4)]
    for i, (x, y) in enumerate(path):
        f = Frame(); f.body(4, squash=i // 2 % 2, look=-1 if x < 6 else 0 if x < 12 else 1); f.fly(x, y, i % 2)
        out.append((f, 220))
    start = walk(4)
    for i, x in enumerate((19, 18)):
        f = Frame(); f.behind(4, lambda f: f.fly(x, 5 - i, i == 0)); f.body(4, look=1); start.append((f, 120))
    return start, out


def scan_floor():
    """Walks to and fro with the glass over the floor; the crumbs look bigger through it."""
    out = []
    for i, x in enumerate([0, 1, 2, 2, 2, 1, 0, 0]):
        f = Frame(); stop = i in (3, 4, 7); down = int(stop or i % 2)
        for crumb in (12, 15, 18): f.dot(crumb, FLOOR, 'd')
        f.body(x, squash=int(stop), look=1, step=0 if stop else 1 + i % 2, eyes='shut' if i == 4 else 'open')
        y = 7 + down
        f.lens(x + 11, y)
        if stop: f.art(x + 13, y + 3, ['dd.', 'ddd'])
        f.line(x + 9, y + 6, x + 11, y + 5, 'h'); f.dot(x + 9, y + 5, 'l')
        out.append((f, (500 if i != 4 else 140) if stop else 160))
    def glass(f, dx):
        for n, crumb in enumerate((18, 15, 12)):
            if dx > -11 + n * 4: f.dot(crumb, FLOOR, 'd')
        f.line(9 + dx, 13, 11 + dx, 12, 'h'); f.lens(11 + dx, 7)
    return pull(glass, [-11, -8, -5, -2]), out


def scan_eye():
    """Holds the glass to its eye, that looks huge, and looks around."""
    out = []
    for ms, sq, look, eye in [(260, 0, 1, 3), (420, 1, 1, 3), (160, 0, 0, 1), (260, 0, -1, 0), (420, 1, -1, 0), (160, 0, 0, 1)]:
        f = Frame(); top = f.body(3, squash=sq, look=look)
        f.lens(8, top + 1, eye); f.line(14, top + 7, 16, top + 9, 'h'); f.line(12, top + 8, 14, top + 8, 'b')
        out.append((f, ms))
    start = []
    for i, (x, lx, ly) in enumerate([(1, 3, 7), (2, 8, 7), (3, 11, 7), (3, 13, 6), (3, 11, 6)]):
        f = Frame()
        def glass(f): f.line(lx + 5, ly + 6, min(lx + 7, 19), ly + 8, 'h'); f.lens(lx, ly)
        if i < 4: f.behind(x, glass); f.body(x, look=1, step=1 + i % 2 if i < 3 else 0)
        else: f.body(x, look=1); glass(f)
        start.append((f, 80))
    return start, out


def scan_folder():
    """Goes over a folder with the glass, up and down."""
    out = []
    for i, dy in enumerate([0, 1, 2, 3, 3, 2, 1, 0]):
        f = Frame(); f.folder(0)
        f.body(0, squash=int(dy > 1), look=1, eyes='shut' if i == 4 else 'open')
        y = 5 + dy; f.lens(12, y)
        f.art(14, y + 3, ['kkk', '...', 'kk.'][dy % 2:dy % 2 + 2])
        f.line(10, y + 6, 12, y + 5, 'h'); f.dot(10, y + 5, 'b')
        out.append((f, 420 if i in (3, 7) else 180))
    start = pull(Frame.folder, [-10, -7, -4, -2])
    for x, y in ((0, 6), (3, 6), (7, 5)):  # Then the glass, that comes from behind the folder's side of its back.
        f = Frame(); f.folder(0); f.behind(0, lambda f: (f.line(x - 1, y + 6, x + 1, y + 5, 'h'), f.lens(x, y))); f.body(0, look=1); start.append((f, 80))
    return start, out


def sweep():
    """Broom from side to side, throwing dust up."""
    out = []
    dust = [[(17, 15), (19, 15), (18, 14)], [(17, 15), (19, 15), (18, 14)], [(18, 13), (19, 15), (17, 12)], [(18, 11), (19, 13), (17, 10)], [(19, 10), (18, 9)], [(19, 8)], [(17, 15)], [(17, 15), (19, 15)]]
    for i, (foot, lag, lift, topx, sq) in enumerate([(12, 0, 0, 14, 0), (13, -1, 0, 14, 1), (15, -1, 0, 13, 1), (16, 1, 1, 12, 0), (16, 1, 2, 12, 0), (15, 0, 2, 13, 0), (14, 0, 1, 13, 0), (12, 0, 0, 14, 0)]):
        f = Frame()
        for x, y in dust[i]: f.dot(x, y, 'd')
        f.broom((topx, 4), foot, lag=lag, lift=lift); x = int(2 <= i <= 5); f.body(x, squash=sq, look=1)
        hand = 9 + sq; f.line(x + 10, hand, round(topx + (foot - topx) * (hand - 4) / (7 - lift)), hand, 'b')
        out.append((f, 110))
    return [], out


def vacuum():
    """Pushes a vacuum cleaner; the crumbs jump into it."""
    out = []
    for i in range(8):
        f = Frame(); x = [0, 1, 2, 2, 1, 1, 0, 0][i]
        for n in range(3):
            left = 19 - (i + n * 3) % 8
            if left > x + 16: f.dot(left, FLOOR - (n + i) % 2 * (left < 19), 'd')
        f.body(x, look=1, squash=int(i in (2, 3)), step=0 if i in (3, 4, 7) else 1 + i % 2)
        f.cleaner(x, i % 2); f.line(x + 10, 8, x + 11, 7, 'b'); f.dot(x + 11, 6, 'b')
        out.append((f, 120))
    return pull(Frame.cleaner, [-9, -6, -3]), out


SPONGE = ['ffff', 'frff', 'wwww']


def scrub():
    """Wipes the glass in front of it with a sponge, among bubbles."""
    out = []
    for i, (dx, dy) in enumerate([(0, 0), (1, 1), (2, 3), (2, 5), (1, 6), (0, 5), (0, 3), (0, 1)]):
        f = Frame()
        for n, (bx, by) in enumerate([(17, 11), (12, 6), (16, 5)]): f.bubble(bx, max(by - (i + n * 3) % 8 // 2, 0))
        f.body(0, squash=int(dy > 3), look=1)
        f.line(10, 10, 12 + dx, 7 + dy, 'b'); f.art(12 + dx, 6 + dy, SPONGE)
        out.append((f, 130))
    return pull(lambda f, dx: f.art(12 + dx, 6, SPONGE), [-8, -5, -2]), out


def jump():
    """A jump with the broom up, among sparkles."""
    out = []
    for i, (up, sq, eyes, ms) in enumerate([(0, 1, 'happy', 140), (2, 0, 'happy', 90), (4, 0, 'happy', 130), (2, 0, 'happy', 90), (0, 1, 'happy', 160), (0, 0, 'happy', 500), (0, 1, 'happy', 300), (0, 0, 'open', 500)]):
        f = Frame(); f.broom((13, 3 - min(up, 3)), 12, lift=up); f.body(0, up=up, squash=sq, look=0, eyes=eyes)
        f.line(10, 10 - up + sq, 12, 10 - up + sq, 'b')
        if 1 <= i <= 6: f.sparkle(17, 4, i % 2 == 0); f.sparkle(18, 10, i % 2 == 1)
        out.append((f, ms))
    return [], out


def dance():
    """From side to side, with music."""
    out = []
    for i in range(8):
        f = Frame(); side = (i + 1) % 4 // 2; lean = i % 2
        f.body(3 + 2 * side, up=lean, squash=1 - lean, look=1 if side else -1, step=0 if not lean else 1 + side, eyes='open' if i in (0, 4) else 'happy')
        x = 3 + 2 * side; y = 8 if lean else 11
        f.line(x - 1, 10, x - 2, y, 'b'); f.line(x + 10, 10, x + 11, 8, 'b')
        f.art(17 if side else 0, 2 + lean, ['.yy', '.y.', 'yy.'])
        out.append((f, 200))
    return walk(3), out


def trophy():
    """Lifts a star over its head."""
    out = []
    for i, (up, ms) in enumerate([(0, 160), (2, 120), (4, 260), (4, 260), (4, 260), (4, 260), (4, 400), (0, 260)]):
        f = Frame(); f.body(4, squash=1, look=0, eyes='happy')
        y = 5 - up
        f.art(6, y, ['...y...', '..yyy..', 'yyywyyy', '.yyyyy.', '.yy.yy.'][:6 if up else 2])
        for x in (3, 14): f.line(x, 11, x, 7 - up // 2, 'b')
        if up == 4: f.sparkle(1, 3, i % 2 == 0); f.sparkle(17, 3, i % 2 == 1); f.sparkle(18, 9, i % 2 == 0)
        out.append((f, ms))
    return walk(4), out


WEED = ['.hoh.', 'h.h.o', 'ohoh.', 'h.oho', '.hh..']


def tumbleweed():
    """Nothing here: a tumbleweed rolls by and it watches it go."""
    out = []
    for i in range(15):
        f = Frame(); x = 20 - 2 * i; gone = i == 14
        weed = WEED if i % 2 else [''.join(r) for r in zip(*WEED[::-1])]
        f.behind(4, lambda f: f.art(x, FLOOR - 4 - [0, 1, 2, 1][i % 4], weed))
        f.body(4, look=0 if gone else 1 if x > 9 else 0 if x > 3 else -1, squash=int(i in (6, 7)), eyes='shut' if gone else 'open')
        out.append((f, 500 if gone else 150))
    return walk(4), out


def box(f, dx=0, lid=True):
    f.art(11 + dx, 10, ['oooooooo' if lid else 'okkkkkko', 'yyyooyyy', 'yyyooyyy', 'yyyyyyyy', 'yyyyyyyy', 'oooooooo'])
    if not lid: f.dot(10 + dx, 9, 'o'); f.dot(19 + dx, 9, 'o')


def moth():
    """Opens a box: only a moth comes out."""
    out = []
    for i, (lid, ms, at) in enumerate([(True, 400, None), (False, 300, None), (False, 600, None), (False, 160, (14, 6)), (False, 160, (13, 4)), (False, 160, (15, 3)), (False, 160, (14, 1)), (False, 160, (16, 0)), (False, 160, (18, -1)), (False, 160, (20, -2)), (False, 140, None), (False, 700, None), (True, 300, None)]):
        f = Frame()
        if at: f.behind(0, lambda f: f.art(*at, ['d.d', 'dhd', 'd.d'] if i % 2 else ['.d.', '.h.', '.d.']))
        box(f, lid=lid); sad = i >= 10
        f.body(0, squash=int(i in (2, 11)), look=0 if sad else 1, eyes='shut' if i == 10 else 'open'); f.line(10, 11, 10, 11, 'b')
        out.append((f, ms))
    return pull(box, [-10, -7, -4, -2]), out


PIECES = [['.rr.', 'rrrr', 'rrrr', '.rr.'], ['llll', 'lwwl', 'lwwl', 'llll'], ['.yy.', 'ywyy', 'yyyy', '.yy.']]


def unpack():
    """Takes the box of the copy and everything flies back to its place."""
    out = []
    for i in range(16):
        f = Frame()
        def pieces(f):
            for n, piece in enumerate(PIECES):
                step = i - 2 - n * 3
                if 0 <= step < 7: f.art(13 + (step + n) % 2, 7 - 2 * step, piece)
        f.behind(0, pieces); box(f, lid=i in (0, 15)); busy = 1 < i < 14
        f.body(0, squash=int(busy and i % 3 == 1), look=1, eyes='happy' if busy else 'open'); f.line(10, 11, 10, 11, 'b')
        out.append((f, 130 if busy else 220))
    return pull(box, [-10, -7, -4, -2]), out


HANDS = [(0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1)]


def clock(f, dx=0, turn=0):
    f.art(11 + dx, 6, ['..ooooo..', '.owwwwwo.'] + ['owwwwwwwo'] * 5 + ['.owwwwwo.', '..ooooo..', '.o.....o.'])
    for (x, y), n, c in ((HANDS[turn // 2 % 8], 2, 'r'), (HANDS[turn % 8], 3, 'k')):
        n -= int(x and y and n == 3); f.line(15 + dx, 10, 15 + dx + x * n, 10 + y * n, c)


def rewind():
    """Turns the hands of a clock back."""
    out = []
    for i in range(16):
        f = Frame(); clock(f, turn=i); f.body(0, squash=i // 2 % 2, look=1, eyes='shut' if i == 9 else 'open'); f.line(10, 10, 10, 10, 'b'); out.append((f, 120))
    return pull(clock, [-10, -7, -4, -2]), out


def story(before, main, after, shifts):
    """Takes something out, uses it once and puts it away as it ended up."""
    f = Frame(); f.body(0, look=1)
    return [], [(f, 80)] + pull(before, shifts) + main + pull(after, shifts)[::-1]


def scene(ms, draw, **body):
    f = Frame(); f.behind(0, draw); f.body(0, **{'look': 1, **body}); f.line(10, 10, 10, 10, 'b')
    return f, ms


def can(f, dx=0, up=0):
    f.art(12 + dx, 6 - up, ['..ddd..', 'ddddddd']); f.art(12 + dx, 9, ['.ddddd.', '.dkdkd.', '.dkdkd.', '.dkdkd.', '.dkdkd.', '.dkdkd.', '.ddddd.'])


def uninstall():
    """Throws the piece into the bin."""
    def toss(at, up): return lambda f: (f.art(*at, PIECES[0]) if at else None, can(f, up=up))
    main = [scene(300, toss(None, 0)), scene(120, toss(None, 3)), scene(120, toss(None, 5))]
    main += [scene(100, toss(at, 5), squash=int(n == 0)) for n, at in enumerate([(6, 3), (8, 0), (11, -1), (13, 1), (13, 4), (13, 7), (13, 10)])]
    main += [scene(100, toss(None, 2)), scene(140, toss(None, 0), squash=1), scene(100, toss(None, 1), eyes='happy'), scene(700, toss(None, 0), eyes='happy')]
    return story(can, main, can, [-10, -7, -4, -2])


def plug(f, dx=0, off=0, spark=False):
    f.line(10 + dx, 10, 11 + dx, 10, 'h'); f.art(12 + dx, 8, ['rr', 'rr', 'rr', 'rr', 'rr']); f.art(14 + dx, 9, ['dd', '..', 'dd'])
    if off is not None: f.art(15 + dx + off, 7, ['yyyy', 'yyyo', 'kyyo', 'yyyo', 'kyyo', 'yyyo', 'oooo'])
    if spark: f.dot(16, 6, 'y'); f.dot(15, 14, 'y'); f.dot(17, 4, 'y')


def unlink():
    """Pulls the plug out of the socket."""
    main = [scene(400, plug)] + [scene(110, lambda f, o=o: plug(f, off=o), squash=o, eyes='shut' if o else 'open') for o in (1, 0, 1, 0)]
    main += [scene(100, lambda f, o=o: plug(f, off=o, spark=o < 5)) for o in (2, 4, 6)] + [scene(700, lambda f: plug(f, off=None), eyes='happy')]
    return story(plug, main, lambda f, dx: plug(f, dx, None), [-10, -7, -4, -2])


GHOST = ['.ddd.', 'dkdkd', 'ddddd', 'ddddd', 'd.d.d']


def ghost():
    """Sucks a ghost in: what was left of something that is gone."""
    out = []
    path = [(20, 2), (18, 1), (16, 2), (15, 1), (15, 2), (15, 5), (16, 8), (17, 11), (18, 13), None, None, None]
    for i, at in enumerate(path):
        f = Frame()
        art = GHOST if i < 6 else ['ddd', 'kdk', 'd.d'] if i < 8 else ['d']
        f.behind(0, lambda f: at and f.art(*at, art))
        f.body(0, look=1, squash=int(i in (6, 7, 8)), eyes='happy' if i > 8 else 'open'); f.cleaner(0, i % 2); f.line(10, 8, 11, 7, 'b'); f.dot(11, 6, 'b')
        out.append((f, 260 if i > 8 else 150))
    return pull(Frame.cleaner, [-9, -6, -3]), out


def torch(f, dx=0, slope=None, eyes=None):
    if slope is not None:
        for x in range(14, 20):
            for y in range(-((x - 12) // 2), (x - 12) // 2 + 1): f.dot(x, 9 + y + round(slope * (x - 13)), 'y')
    if eyes is not None: f.art(eyes, 2, GHOST)
    f.art(10 + dx, 8, ['..dd', 'rrdd', '..dd'])


def look_for():
    """Looks with a torch and finds a ghost hiding."""
    steps = [(300, None, None), (260, 0, None), (200, .4, None), (300, .7, None), (200, .4, None), (200, 0, None), (160, -.5, 18), (160, -.8, 16), (600, -.8, 15), (160, -.8, 17), (160, -.5, 19), (200, 0, None), (200, None, None)]
    return pull(torch, [-9, -6, -3]), [scene(ms, lambda f, s=s, e=e: torch(f, 0, s, e), squash=int(s is not None and s > .5), eyes='happy' if e == 15 else 'open') for ms, s, e in steps]


def zipped(f, dx=0, open_=0):
    if open_ > 2: f.art(13 + dx, max(1, 7 - open_), ['lllll', 'lwwwl', 'ldddl', 'lwwwl', 'ldddl', 'lwwwl', 'lllll'])
    f.art(11 + dx, 5, ['ooo......'] + ['yyyyyyyyy'] * 9 + ['ooooooooo'])
    for y in range(6, 15): f.art(14 + dx, y, ['kkk' if y < 6 + open_ else ['.k.', '.d.'][y % 2]])
    f.art(14 + dx, 6 + open_, ['rrr'])


def unzip():
    """Opens the zipper of the folder to see what is inside."""
    steps = [0, 1, 2, 3, 4, 5, 6, 6, 6, 5, 4, 3, 2, 1]
    return pull(zipped, [-10, -7, -4, -2]), [scene(700 if n == 7 else 110, lambda f, o=o: zipped(f, 0, o), squash=int(o > 3), eyes='happy' if n == 7 else 'open') for n, o in enumerate(steps)]


def bulb(f, dx=0, lit=False, rays=0):
    c = 'y' if lit else 'd'
    f.art(13 + dx, 4, [r.replace('c', c) for r in ['.ccc.', 'cwccc', 'cwccc', 'ccccc', '.ccc.', '.hhh.', '.hhh.']]); f.line(11 + dx, 10, 13 + dx, 10, 'b')
    if rays:
        for x, y in [[(15, 2), (11, 6), (19, 6)], [(12, 3), (18, 3), (19, 9)]][rays - 1]: f.dot(x, y, 'y')


def turn(on):
    main = [scene(500, lambda f: bulb(f, lit=not on), eyes='open'), scene(120, lambda f: bulb(f, lit=not on), squash=1, eyes='shut')]
    main += [scene(240, lambda f, i=i: bulb(f, lit=on, rays=(1 + i % 2) * on), eyes='happy' if on else 'shut', look=1 if on else 0) for i in range(5)]
    return story(lambda f, dx: bulb(f, dx, not on), main, lambda f, dx: bulb(f, dx, on), [-9, -6, -3])


def turn_on():
    """A light bulb goes on."""
    return turn(True)


def turn_off():
    """The light bulb goes out."""
    return turn(False)


SHEET = ['lllll', 'lwwwl', 'ldddl', 'lwwwl', 'ldddl', 'lwwwl', 'lllll']


def shredder(f, dx=0, down=0, strips=0):
    if down < 9: f.art(13 + dx, 1 + down, SHEET[:9 - down])
    f.art(11 + dx, 8, ['ddkkkkkdd', 'ddddddddd', 'drddddddd', 'ddddddddd'])
    for x in (11, 19): f.line(x + dx, 12, x + dx, 15, 'd')
    for n, x in enumerate(range(13, 18, 2)): f.line(x + dx, 12, x + dx, 11 + min(strips + n % 2, 4), 'l') if strips else None


def shred():
    """Puts the copy through the shredder."""
    main = [scene(400, shredder)] + [scene(150, lambda f, n=n: shredder(f, 0, n, max(0, n - 3)), squash=n % 2) for n in range(1, 9)]
    main += [scene(700, lambda f: shredder(f, 0, 9, 4), eyes='happy')]
    return story(shredder, main, lambda f, dx: shredder(f, dx, 9, 4), [-10, -7, -4, -2])


def notes(f, dx=0, strike=0, left=5, rows=4):
    f.art(12 + dx, 4, ['rrrrrrrr'] + ['dwwwwwwd'] * 10 + ['dddddddd'])
    for n in range(rows):
        if n != 1 or rows < 4 or left: f.line(13 + dx, 6 + 2 * n, (12 + (left if n == 1 and rows == 4 else [5, 5, 4, 5][n])) + dx, 6 + 2 * n, 'k')
    if strike: f.line(13 + dx, 8, 12 + strike + dx, 8, 'r')


def cross_out():
    """Crosses a line off the list."""
    def pencil(x, **k): return lambda f: (notes(f, **k), f.line(x, 9, x + 2, 11, 'o'))
    main = [scene(400, notes)] + [scene(110, pencil(12 + n, strike=n)) for n in range(1, 6)] + [scene(300, lambda f: notes(f, strike=5), squash=1)]
    main += [scene(90, lambda f, n=n: notes(f, strike=n, left=n)) for n in (3, 1)] + [scene(120, lambda f: notes(f, left=0)), scene(600, lambda f: notes(f, rows=3), eyes='happy')]
    return story(notes, main, lambda f, dx: notes(f, dx, rows=3), [-9, -6, -3])


def shop(f, dx=0, shut=0, lock=False):
    f.art(11 + dx, 5, ['ryryryryr', 'ryryryryr', 'r.r.r.r.r'])
    f.art(12 + dx, 10, ['.b.f.r.', 'bb.ff.r', 'ooooooo', 'yyyyyyy', 'yyyyyyy', 'yyyyyyy'])
    for y in range(8, 8 + shut): f.line(12 + dx, y, 18 + dx, y, 'd' if y % 2 else 's')
    for x in (11, 19): f.line(x + dx, 8, x + dx, 15, 'h')
    if lock: f.art(14 + dx, 12, ['yyy', 'yoy'])


def close_shop():
    """Pulls the shutter of a little shop down and locks it."""
    main = [scene(400, shop)] + [scene(100, lambda f, n=n: shop(f, 0, n), squash=n % 2) for n in range(1, 9)]
    main += [scene(160, lambda f: shop(f, 0, 8, True), squash=1, eyes='shut'), scene(700, lambda f: shop(f, 0, 8, True), eyes='happy')]
    return story(shop, main, lambda f, dx: shop(f, dx, 8, True), [-10, -7, -4, -2])


def bag(f, dx=0, tied=False):
    f.art(12 + dx, 8, (['..d.d..', '...r...', '..ddd..'] if tied else ['.......', 'd.....d', 'dkkkkkd']) + ['.ddddd.', 'ddddddd', 'ddddddd', 'ddddddd', '.ddddd.'])


def bag_up():
    """Throws several pieces into a bag, one after another, and ties it."""
    def toss(i):
        def draw(f):
            for n, piece in enumerate(PIECES):
                if 0 <= i - 2 * n < 5: f.art(*[(7, 3), (9, 0), (12, 0), (13, 3), (13, 7)][i - 2 * n], piece)
            bag(f)
        return draw
    main = [scene(300, bag)] + [scene(110, toss(i), squash=int(i in (0, 2, 4))) for i in range(9)]
    main += [scene(140, lambda f: bag(f, tied=True), squash=1, eyes='shut'), scene(700, lambda f: bag(f, tied=True), eyes='happy')]
    return story(bag, main, lambda f, dx: bag(f, dx, True), [-9, -6, -4, -2])


def old_box(f, dx=0, fallen=0):
    f.art(11 + dx, 10 + fallen, ['hhhhhddd', 'oooohdhd', 'ooooohdd', 'dhoooood', 'ddhooooo', 'hhhhhhhh'][fallen:])


def crumble():
    """Blows on an old box full of cobwebs and it turns to dust."""
    def dust(n): return lambda f: (old_box(f, 0, n), [f.dot(11 + (k * 3 + n) % 8, 9 + n - (k + n) % 4, 'd') for k in range(4)])
    main = [scene(500, old_box), scene(260, old_box, squash=1, eyes='shut')]
    main += [scene(110, lambda f, x=x: (old_box(f), f.dot(x, 8, 'g'), f.dot(x + 2, 7, 'g'), f.dot(x + 1, 9, 'g'))) for x in (11, 14, 17)]
    main += [scene(120, dust(n)) for n in range(1, 7)] + [scene(160, lambda f: f.line(12, 15, 17, 15, 'd')), scene(160, lambda f: f.line(14, 15, 16, 15, 'd')), scene(700, lambda f: None, eyes='happy')]
    return story(old_box, main, lambda f, dx: None, [-10, -7, -4, -2])


# The first of `idle` is the one between the others.
MOODS = {'idle': [rest, sleep, coffee, wave, butterfly], 'scan': [scan_floor, scan_eye, scan_folder], 'clean': [sweep, vacuum, scrub], 'done': [jump, dance, trophy], 'empty': [tumbleweed, moth], 'restore': [unpack, rewind],
         'uninstall': [uninstall], 'unlink': [unlink], 'on': [turn_on], 'off': [turn_off], 'look': [look_for], 'zip': [unzip], 'leftovers': [ghost], 'forget': [shred], 'unlist': [cross_out], 'market': [close_shop], 'many': [bag_up], 'expire': [crumble]}
BROOM = [rest, sleep, sweep, jump]
rows, info = [away()], {'away': [ms for _, ms in away()], 'animations': []}
for mood, list_ in MOODS.items():
    for animation in list_:
        start, repeat = animation(); rows.append(start + repeat)
        info['animations'].append({'mood': mood, 'broom': animation in BROOM, 'start': len(start), 'ms': [ms for _, ms in start + repeat]})
sheet = Image.new('RGBA', (W * max(map(len, rows)), H * len(rows)))
for r, frames in enumerate(rows):
    for c, (f, _) in enumerate(frames): sheet.paste(f.im, (c * W, r * H))
here = os.path.dirname(os.path.abspath(__file__))
sheet.save(here + '/mascot.png', optimize=True)
json.dump(info, open(here + '/mascot.json', 'w'))

logo = rows[1][0][0].im.crop((0, 1, 16, 17))
def icon(size):
    cell = size // 16; im = Image.new('RGBA', (size, size)); im.paste(logo.resize((16 * cell,) * 2, 0), ((size - 16 * cell) // 2,) * 2); return im
icon(256).save(here + '/icon.png', optimize=True)
sizes = [256, 128, 96, 64, 48, 40, 32, 24, 20, 16]
icon(256).save(here + '/icon.ico', sizes=[(n, n) for n in sizes], append_images=[icon(n) for n in sizes[1:]])
cells = [(x, y, logo.getpixel((x, y))) for y in range(16) for x in range(16)]
open(here + '/icon.svg', 'w').write('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" shape-rendering="crispEdges">'
    + ''.join('<path fill="#%02x%02x%02x" d="M%d %dh1v1h-1z"/>' % (*c[:3], x, y) for x, y, c in cells if c[3]) + '</svg>\n')
