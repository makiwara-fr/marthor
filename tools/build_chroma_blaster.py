"""Génère assets/models/chroma_blaster.glb (Fusil Chromatique, accélérateur à plasma à rails fendus).

    blender -b --factory-startup -P tools/build_chroma_blaster.py [-- sortie.glb] [--preview]

Contrat avec src/weapon.rs : `energy_core` (cristal en lévitation), `muzzle_ring` (anneau de bouche),
`accent_*` (pièces lumineuses teintées par la couleur du prochain tir) et `bolt_carrier` (collier qui
recule au tir). Poignée et garde-main partagent les cotes du HK416F pour que les mains s'y posent.
"""
import math
import os
import sys

from mathutils import Matrix

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from weapon_kit import *  # noqa: E402,F403
from weapon_kit import _raw  # noqa: E402

reset()
surface('ceramic', (0.66, 0.68, 0.71), 0.30, 0.0, wear=0.40, grain=0.03, mottling=0.03, wear_color=(0.34, 0.35, 0.38))
surface('graphite', (0.055, 0.060, 0.072), 0.44, 0.15, wear=0.35, grain=0.12, wear_color=(0.24, 0.26, 0.30))
surface('titanium', (0.30, 0.32, 0.36), 0.32, 0.55, wear=0.35, grain=0.10, brushed=True, wear_color=(0.55, 0.57, 0.62))
surface('grip', (0.028, 0.030, 0.036), 0.72, 0.0, wear=0.10, grain=0.40, grain_scale=1500, wear_color=(0.09, 0.09, 0.10))
surface('void', (0.008, 0.009, 0.012), 0.55)
flat('decal', (0.10, 0.11, 0.13), 0.5)
flat('screen', (0.006, 0.010, 0.016), 0.12)
flat('containment_glass', (0.55, 0.80, 0.95), 0.04, 0.0, alpha=0.12)
flat('accent', (0.10, 0.75, 1.0), 0.2, emission=(0.10, 0.75, 1.0), strength=3.0)  # remplacé en jeu

AXIS = 0.004  # hauteur de l'axe du plasma


def both(pts, x0, x1, mat, bevel=0.0008, notches=(), **k):
    """Pièce symétrique sur les deux flancs ; `notches` : silhouettes creusées à 3 mm de la surface."""
    for s in (-1, 1):
        cuts = [side_raw(n, *sorted((s * (x1 - 0.003), s * (x1 + 0.01)))) for n in notches]
        side(pts, *sorted((s * x0, s * x1)), mat, bevel, cuts=cuts, **k)


group('receiver_body')

# Châssis graphite : dos plongeant, puits de cellule et pontet intégrés
side([(-0.1180, -0.0300), (-0.1180, 0.0300), (-0.0950, 0.0360), (0.0900, 0.0330), (0.1250, 0.0180), (0.1250, -0.0080),
      (0.0950, -0.0270), (-0.0300, -0.0290), (-0.0360, -0.0480), (-0.0980, -0.0480), (-0.1040, -0.0300)],
     -0.0150, 0.0150, 'graphite', 0.0022, segments=3,
     cuts=[top_raw([(-0.0118, -0.0930), (0.0118, -0.0930), (0.0118, -0.0400), (-0.0118, -0.0400)], -0.07, -0.02)])

# Coques céramiques à facettes, séparées par des joints creux
both([(-0.1240, 0.0080), (-0.1080, 0.0330), (-0.0420, 0.0370), (-0.0560, 0.0080)], 0.0140, 0.0225, 'ceramic', 0.0026, segments=4)
both([(-0.0530, 0.0080), (-0.0390, 0.0370), (0.0420, 0.0350), (0.0640, 0.0090), (0.0560, 0.0000), (-0.0470, 0.0000)],
     0.0140, 0.0245, 'ceramic', 0.0028, segments=4, notches=[
         [(-0.0230 + i * 0.0095, 0.0110), (-0.0185 + i * 0.0095, 0.0110), (-0.0125 + i * 0.0095, 0.0235),
          (-0.0170 + i * 0.0095, 0.0235)] for i in range(5)])
both([(0.0670, 0.0090), (0.0450, 0.0345), (0.0900, 0.0325), (0.1240, 0.0180), (0.1240, 0.0020), (0.1050, -0.0060),
      (0.0800, -0.0060)], 0.0140, 0.0215, 'ceramic', 0.0026, segments=4)
both([(-0.1180, 0.0045), (-0.0580, 0.0045), (-0.0480, -0.0040), (-0.0560, -0.0265), (-0.1010, -0.0265), (-0.1180, -0.0120)],
     0.0140, 0.0195, 'graphite', 0.0018, segments=3)
both([(-0.0420, -0.0040), (0.0580, -0.0040), (0.0720, -0.0230), (-0.0340, -0.0250)], 0.0140, 0.0180, 'titanium', 0.0012)
for s in (-1, 1):
    for z, y in ((-0.1080, -0.0060), (-0.0640, -0.0200), (0.1130, 0.0100)):
        x = {-0.1080: 0.0197, -0.0640: 0.0197, 0.1130: 0.0217}[z]
        screw(s * x, y, z, 0.0030, 'titanium', s)
    cyl((s * 0.0185, -0.0140, 0.0420), 0.0062, 0.0040, 'graphite', 'x', 0.0010,
        cuts=[cyl_raw((s * 0.0205, -0.0140, 0.0420), 0.0042, 0.0016, 'x', 28)])
text('CHROMA-7', -0.0247, 0.0030, 0.0040, 0.0060, 'decal')
text('CHROMA-7', 0.0247, 0.0030, 0.0450, 0.0060, 'decal', 1)
text('PLASMA ACCEL.  25 ORB', -0.0197, -0.0235, -0.0980, 0.0032, 'decal')

# Rail fendu supérieur : lame céramique effilée sur âme graphite
for y0, y1, w, mat, z0 in ((0.0165, 0.0235, 0.0130, 'graphite', -0.4320), (0.0215, 0.0345, 0.0165, 'ceramic', -0.4160)):
    top([(-w, -0.1140), (w, -0.1140), (w, -0.3000), (w * 0.62, z0), (-w * 0.62, z0), (-w, -0.3000)], y0, y1, mat, 0.0024,
        segments=4, cuts=[] if mat == 'graphite' else [
            box_raw((0, 0.0345, -0.1700 - i * 0.0160), (0.0150, 0.0050, 0.0070)) for i in range(6)])
# Rail inférieur : garde-main facetté aux cotes de la main de soutien
front([(-0.0150, -0.0320), (0.0150, -0.0320), (0.0265, -0.0220), (0.0265, -0.0130), (0.0190, -0.0085), (-0.0190, -0.0085),
       (-0.0265, -0.0130), (-0.0265, -0.0220)], -0.3500, -0.1140, 'graphite', 0.0022, segments=3)
top([(-0.0165, -0.3480), (0.0165, -0.3480), (0.0100, -0.4320), (-0.0100, -0.4320)], -0.0285, -0.0110, 'ceramic', 0.0030, segments=4)
both([(-0.3380, -0.0230), (-0.1300, -0.0230), (-0.1220, -0.0120), (-0.3280, -0.0120)], 0.0255, 0.0300, 'ceramic', 0.0018, segments=3)
for i in range(9):
    box((0, -0.0322, -0.1900 - i * 0.0130), (0.0260, 0.0030, 0.0060), 'grip', 0.0010)

# Bobines supraconductrices et entretoises entre les deux rails
for i, z in enumerate((-0.2350, -0.2750, -0.3150, -0.3550, -0.3950)):
    r = 0.0150 - i * 0.0005
    lathe([(z - 0.0050, r - 0.0045), (z - 0.0050, r - 0.0012), (z - 0.0030, r), (z + 0.0030, r), (z + 0.0050, r - 0.0012),
           (z + 0.0050, r - 0.0045)], 'titanium', y=AXIS, closed=True, n=48)
    for s in (-1, 1):
        box((s * (r - 0.0005), AXIS, z), (0.0034, 0.0070, 0.0050), 'graphite', 0.0006)
lathe([(-0.1100, 0.0145), (-0.1350, 0.0145), (-0.1400, 0.0110), (-0.1440, 0.0110)], 'titanium', y=AXIS, n=48)
# Mors de bouche tenant l'anneau d'émission
lathe([(-0.4180, 0.0120), (-0.4180, 0.0185), (-0.4230, 0.0215), (-0.4360, 0.0215), (-0.4400, 0.0195), (-0.4400, 0.0150)],
      'graphite', y=AXIS, closed=True, n=48)
for i in range(6):
    a = math.tau * (i + 0.5) / 6
    o = box_raw((0, 0.0215, -0.4320), (0.0080, 0.0050, 0.0260))
    o.data.transform(Matrix.Translation(to_blender((0, AXIS, 0))) @ Matrix.Rotation(a, 4, 'Y'))
    finish(o, 'ceramic', 0.0010)

# Chambre de confinement : deux flasques, quatre longerons, berceau
CORE = (0, 0.0590, -0.0300)
side([(-0.0780, 0.0330), (-0.0680, 0.0430), (0.0080, 0.0430), (0.0180, 0.0330)], -0.0125, 0.0125, 'graphite', 0.0018, segments=3)
for z, d in ((-0.0640, -1), (0.0040, 1)):
    lathe([(z - 0.0050, 0.0205), (z - 0.0030, 0.0225), (z + 0.0030, 0.0225), (z + 0.0050, 0.0205)], 'ceramic', y=CORE[1], n=48,
          bevel=0.0008)
    lathe([(z + d * 0.0045, 0.0140), (z + d * 0.0075, 0.0120)], 'titanium', y=CORE[1], n=40)
for a in (45, 135, 225, 315):
    x, y = 0.0195 * math.cos(math.radians(a)), CORE[1] + 0.0195 * math.sin(math.radians(a))
    cyl((x, y, CORE[2]), 0.0017, 0.0640, 'titanium', n=14)
for z, d in ((-0.0580, 1), (-0.0020, -1)):   # pointes de champ magnétique
    lathe([(z - d * 0.0035, 0.0080), (z + d * 0.0070, 0.0016)], 'titanium', y=CORE[1], n=24)

# Afficheur arrière incliné vers le tireur
side([(0.0420, 0.0330), (0.0560, 0.0560), (0.0640, 0.0580), (0.0800, 0.0330)], -0.0190, 0.0190, 'graphite', 0.0020, segments=3)
A, B = Vector((0, 0.0560, 0.0660)), Vector((0, 0.0365, 0.0785))
DIR, OUT = (B - A).normalized(), Vector((0, 0.0125, 0.0195)).normalized()


def on_screen(u0, u1, v0, v1, lift, mat):
    """Plaque posée sur l'afficheur : u en largeur, v de haut en bas (0..1)."""
    L = (B - A).length
    c = [A + DIR * (v * L) + OUT * lift + Vector((u, 0, 0)) for u, v in ((u0, v0), (u1, v0), (u1, v1), (u0, v1))]
    d = [p - OUT * 0.0006 for p in c]
    o = _raw([tuple(p) for p in c + d], [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    return finish(o, mat, 0)


on_screen(-0.0165, 0.0165, 0.06, 0.94, 0.0006, 'screen')

# Pontet, détente et poignée
side([(-0.0310, -0.0280), (-0.0270, -0.0280), (-0.0150, -0.0545), (0.0300, -0.0580), (0.0420, -0.0270), (0.0465, -0.0270),
      (0.0340, -0.0630), (-0.0180, -0.0590)], -0.0065, 0.0065, 'titanium', 0.0012, segments=3)
side([(0.0140, -0.0260), (0.0230, -0.0260), (0.0190, -0.0370), (0.0175, -0.0490), (0.0135, -0.0510), (0.0140, -0.0380)],
     -0.0036, 0.0036, 'ceramic', 0.0010)
grip = []
for t, hd, hw in ((0.0, 0.0240, 0.0125), (0.12, 0.0205, 0.0140), (0.28, 0.0200, 0.0154), (0.46, 0.0212, 0.0162),
                  (0.64, 0.0212, 0.0160), (0.82, 0.0204, 0.0154), (1.0, 0.0206, 0.0156)):
    grip.append((-0.0250 - 0.1040 * t, 0.0590 + 0.0360 * t, hw, hd, 2.9, 0.16))
loft(grip, 'grip', 0.0018, 32, segments=3)
loft([(-0.1285, 0.0949, 0.0168, 0.0222, 3.2, 0.16), (-0.1375, 0.0975, 0.0160, 0.0212, 3.2, 0.16)], 'ceramic', 0.0022, segments=3)

# Crosse squelette : un seul bras anguleux et appui d'épaule
side([(0.1200, 0.0160), (0.1200, -0.0060), (0.1600, -0.0110), (0.2350, -0.0700), (0.2500, -0.0920), (0.2660, -0.0920),
      (0.2740, 0.0100), (0.2660, 0.0210), (0.1500, 0.0210)], -0.0110, 0.0110, 'graphite', 0.0026, segments=3, cuts=[
    side_raw([(0.1780, 0.0010), (0.2540, 0.0010), (0.2520, -0.0640), (0.2420, -0.0580)], -0.03, 0.03)])
both([(0.1420, 0.0040), (0.1560, 0.0200), (0.2600, 0.0200), (0.2640, 0.0050)], 0.0100, 0.0165, 'ceramic', 0.0026, segments=4)
side([(0.2660, 0.0220), (0.2780, 0.0200), (0.2820, 0.0080), (0.2760, -0.0920), (0.2620, -0.0960)], -0.0150, 0.0150, 'grip',
     0.0032, segments=4)

# Cellule d'énergie (chargeur) inclinée vers l'avant
cell = [(-0.0910, -0.0300), (-0.0420, -0.0300), (-0.0480, -0.1180), (-0.0560, -0.1290), (-0.1010, -0.1290), (-0.1060, -0.1200)]
side(cell, -0.0110, 0.0110, 'graphite', 0.0022, segments=3)
both([(-0.0930, -0.0560), (-0.0860, -0.0560), (-0.0940, -0.1190), (-0.1010, -0.1190)], 0.0095, 0.0135, 'ceramic', 0.0014)
both([(-0.0560, -0.0560), (-0.0480, -0.0560), (-0.0535, -0.1190), (-0.0615, -0.1190)], 0.0095, 0.0135, 'ceramic', 0.0014)
side([(-0.1070, -0.1250), (-0.0500, -0.1250), (-0.0530, -0.1350), (-0.1040, -0.1350)], -0.0135, 0.0135, 'titanium', 0.0020, segments=3)

# === Verrières ======================================================================================
group('containment_glass')
lathe([(-0.0610, 0.0172), (0.0010, 0.0172)], 'containment_glass', y=CORE[1], n=40, bevel=0)

# === Pièces lumineuses ==============================================================================
group('accent_strips')
lathe([(-0.1420, 0.0062), (-0.4300, 0.0050)], 'accent', y=AXIS, n=24, bevel=0)                    # plasma
for z in (-0.2550, -0.2950, -0.3350, -0.3750):
    lathe([(z - 0.0010, 0.0060), (z - 0.0010, 0.0098), (z + 0.0010, 0.0098), (z + 0.0010, 0.0060)], 'accent', y=AXIS,
          closed=True, n=32, bevel=0)
both([(-0.0545, 0.0070), (-0.0405, 0.0368), (-0.0390, 0.0350), (-0.0520, 0.0070)], 0.0140, 0.0205, 'accent', 0)
both([(0.0655, 0.0085), (0.0435, 0.0345), (0.0452, 0.0335), (0.0672, 0.0085)], 0.0140, 0.0195, 'accent', 0)
both([(-0.3300, -0.0184), (-0.1300, -0.0184), (-0.1290, -0.0168), (-0.3290, -0.0168)], 0.0290, 0.0303, 'accent', 0)
both([(0.1580, 0.0105), (0.2540, 0.0105), (0.2550, 0.0123), (0.1590, 0.0123)], 0.0150, 0.0168, 'accent', 0)
for s in (-1, 1):
    cyl((s * 0.0196, -0.0140, 0.0420), 0.0030, 0.0020, 'accent', 'x', 0, 24)
for i in range(5):  # niveaux de charge de la cellule
    y = -0.0640 - i * 0.0112
    z = -0.0740 - (i * 0.0112) * 0.105
    both([(z - 0.0085, y), (z + 0.0085, y), (z + 0.0077, y - 0.0072), (z - 0.0093, y - 0.0072)], 0.0104, 0.0116, 'accent', 0)
for i in range(7):  # histogramme et ligne d'état de l'afficheur
    u = -0.0132 + i * 0.0040
    on_screen(u, u + 0.0026, 0.72 - (0.16 + 0.055 * i), 0.72, 0.0010, 'accent')
on_screen(-0.0132, 0.0134, 0.79, 0.85, 0.0010, 'accent')

group('muzzle_ring', (0, AXIS, -0.4360))
lathe([(-0.4360 + 0.0032 * math.cos(t), 0.0148 + 0.0032 * math.sin(t)) for t in (math.tau * i / 14 for i in range(14))],
      'accent', y=AXIS, closed=True, n=48, bevel=0)

group('energy_core', CORE)
bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=0.0125, location=to_blender(CORE))
o = bpy.context.object
bpy.ops.object.transform_apply(location=True)
finish(o, 'accent', 0, smooth=5)

# === Collier d'accélération mobile (recule au tir) ===================================================
group('bolt_carrier', (0, AXIS, -0.2100))
lathe([(-0.2200, 0.0085), (-0.2200, 0.0125), (-0.2170, 0.0145), (-0.2030, 0.0145), (-0.2000, 0.0125), (-0.2000, 0.0085)],
      'ceramic', y=AXIS, closed=True, n=48, bevel=0.0008)
for s in (-1, 1):
    box((s * 0.0150, AXIS, -0.2100), (0.0060, 0.0060, 0.0150), 'titanium', 0.0010)

args = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
paths = [a for a in args if not a.startswith('--')]
export(os.path.abspath(paths[0]) if paths else os.path.join(HERE, '..', 'assets', 'models', 'chroma_blaster.glb'),
       'chroma_blaster_root', bake='--preview' not in args)
