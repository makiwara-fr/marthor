"""Boîte à outils Blender pour générer les armes de Marthor (géométrie biseautée + bake PBR).

Toutes les coordonnées sont celles du jeu (Bevy / glTF) : X droite, Y haut, -Z vers la bouche, en mètres.
"""
import math
import os
import tempfile

import bpy
from mathutils import Matrix, Vector

GROUPS = {}      # nom du noeud -> liste d'objets
PIVOTS = {}      # nom du noeud -> pivot (coordonnées jeu)
SURFACES = {}    # nom -> paramètres de surface bakés dans l'atlas
_mats = {}
_group = None


def to_blender(p):
    return Vector((p[0], -p[2], p[1]))


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    GROUPS.clear(), PIVOTS.clear(), _mats.clear()


def group(name, pivot=(0, 0, 0)):
    """Les pièces créées ensuite appartiennent au noeud glTF `name`, articulé autour de `pivot`."""
    global _group
    _group = name
    GROUPS.setdefault(name, [])
    PIVOTS[name] = pivot


# --- Matériaux -----------------------------------------------------------------------------------

def surface(name, color, rough, metal=0.0, wear=0.0, wear_color=(0.30, 0.30, 0.31), grain=0.15,
            grain_scale=2500.0, mottling=0.12, brushed=False):
    SURFACES[name] = dict(color=color, rough=rough, metal=metal, wear=wear, wear_color=wear_color,
                          grain=grain, grain_scale=grain_scale, mottling=mottling, brushed=brushed)


def flat(name, color, rough=0.5, metal=0.0, emission=None, strength=1.0, alpha=1.0):
    """Matériau uni exporté tel quel (peinture, verre, pièces lumineuses), hors atlas."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes['Principled BSDF']
    b.inputs['Base Color'].default_value = (*color, 1)
    b.inputs['Roughness'].default_value = rough
    b.inputs['Metallic'].default_value = metal
    if emission:
        b.inputs['Emission Color'].default_value = (*emission, 1)
        b.inputs['Emission Strength'].default_value = strength
    if alpha < 1:
        b.inputs['Alpha'].default_value = alpha
        m.surface_render_method = 'BLENDED'
    else:
        m.use_backface_culling = True
    _mats[name] = m


def material(name):
    if name not in _mats:
        _mats[name] = _surface_material(name, SURFACES[name])
    return _mats[name]


def _surface_material(name, s):
    """Usure des arêtes, crasse dans les creux et grain, réunis dans un graphe prêt à baker."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    N, L = nt.nodes, nt.links

    def math_node(op, a, b=None, clamp=False):
        n = N.new('ShaderNodeMath')
        n.operation, n.use_clamp = op, clamp
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                L.new(v, n.inputs[i])
        return n.outputs[0]

    def noise(scale, detail=3, stretch=None):
        n = N.new('ShaderNodeTexNoise')
        n.inputs['Scale'].default_value, n.inputs['Detail'].default_value = scale, detail
        src = coord.outputs['Object']
        if stretch:
            mp = N.new('ShaderNodeMapping')
            mp.inputs['Scale'].default_value = stretch
            L.new(src, mp.inputs[0])
            src = mp.outputs[0]
        L.new(src, n.inputs['Vector'])
        return n.outputs[0]

    def mix(fac, a, b, kind='MIX'):
        n = N.new('ShaderNodeMix')
        n.data_type, n.blend_type = 'RGBA', kind
        for sock, v in ((n.inputs[0], fac), (n.inputs[6], a), (n.inputs[7], b)):
            if isinstance(v, tuple):
                sock.default_value = (*v, 1)
            elif isinstance(v, (int, float)):
                sock.default_value = v
            else:
                L.new(v, sock)
        return n.outputs[2]

    coord = N.new('ShaderNodeTexCoord')
    geo = N.new('ShaderNodeNewGeometry')
    bev = N.new('ShaderNodeBevel')
    bev.samples, bev.inputs[0].default_value = 6, 0.0011
    dot = N.new('ShaderNodeVectorMath')
    dot.operation = 'DOT_PRODUCT'
    L.new(bev.outputs[0], dot.inputs[0])
    L.new(geo.outputs['True Normal'], dot.inputs[1])
    edge = math_node('MULTIPLY', math_node('SUBTRACT', 1.0, dot.outputs['Value']), 9.0, True)
    patch = math_node('MULTIPLY', math_node('SUBTRACT', noise(55, 5), 0.40), 4.0, True)
    wear = math_node('MULTIPLY', math_node('MULTIPLY', edge, patch), s['wear'], True)

    ao = N.new('ShaderNodeAmbientOcclusion')
    ao.samples, ao.inputs['Distance'].default_value = 12, 0.022
    ao_v = ao.outputs['AO']
    dirt = math_node('SUBTRACT', 1.0, ao_v, True)

    blotch = noise(28, 4)
    c = s['color']
    lo = tuple(v * (1 - s['mottling']) for v in c)
    hi = tuple(v * (1 + s['mottling']) for v in c)
    col = mix(blotch, lo, hi)
    col = mix(math_node('MULTIPLY', dirt, 0.55), col, tuple(v * 0.35 for v in c))
    col = mix(wear, col, s['wear_color'])

    stretch = (1, 0.04, 1) if s['brushed'] else None
    fine = noise(s['grain_scale'], 2, stretch)
    rough = math_node('ADD', s['rough'], math_node('MULTIPLY', math_node('SUBTRACT', blotch, 0.5), 0.22))
    rough = math_node('ADD', rough, math_node('MULTIPLY', dirt, 0.15))
    rough = math_node('SUBTRACT', rough, math_node('MULTIPLY', wear, 0.14), True)
    metal = math_node('MAXIMUM', s['metal'], math_node('MULTIPLY', wear, 0.55), True)
    orm = N.new('ShaderNodeCombineColor')
    for i, v in enumerate((ao_v, rough, metal)):
        L.new(v, orm.inputs[i])

    bump = N.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = s['grain']
    bump.inputs['Distance'].default_value = 0.0004
    L.new(fine, bump.inputs['Height'])
    bsdf = N['Principled BSDF']
    L.new(col, bsdf.inputs['Base Color'])
    L.new(rough, bsdf.inputs['Roughness'])
    L.new(metal, bsdf.inputs['Metallic'])
    L.new(bump.outputs[0], bsdf.inputs['Normal'])

    emit = N.new('ShaderNodeEmission')
    emit.name = 'BAKE_EMIT'
    img = N.new('ShaderNodeTexImage')
    img.name = 'BAKE_IMG'
    m['passes'] = True
    for tag, sock in (('BAKE_COLOR', col), ('BAKE_ORM', orm.outputs[0])):
        r = N.new('NodeReroute')
        r.name = tag
        L.new(sock, r.inputs[0])
    return m


# --- Géométrie -----------------------------------------------------------------------------------

def _apply(o, mod):
    with bpy.context.temp_override(object=o, active_object=o, selected_objects=[o]):
        bpy.ops.object.modifier_apply(modifier=mod.name)


def _raw(verts, faces):
    me = bpy.data.meshes.new('m')
    me.from_pydata([to_blender(v) for v in verts], [], faces)
    o = bpy.data.objects.new('o', me)
    bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.objects.active = o
    o.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT')
    bpy.ops.mesh.select_all(action='SELECT')
    bpy.ops.mesh.normals_make_consistent(inside=False)
    bpy.ops.object.mode_set(mode='OBJECT')
    o.select_set(False)
    return o


def finish(o, mat, bevel=0.0, cuts=(), segments=2, smooth=38):
    """Perce, biseaute, lisse et range la pièce dans le noeud courant."""
    for c in cuts:
        mod = o.modifiers.new('b', 'BOOLEAN')
        mod.object, mod.solver, mod.operation = c, 'EXACT', 'DIFFERENCE'
        _apply(o, mod)
        bpy.data.objects.remove(c)
    if bevel > 0:
        mod = o.modifiers.new('v', 'BEVEL')
        mod.width, mod.segments = bevel, segments
        mod.limit_method, mod.angle_limit = 'ANGLE', math.radians(32)
        mod.use_clamp_overlap, mod.miter_outer = True, 'MITER_ARC'
        _apply(o, mod)
    o.data.shade_smooth()
    o.data.set_sharp_from_angle(angle=math.radians(smooth))
    mod = o.modifiers.new('w', 'WEIGHTED_NORMAL')
    mod.keep_sharp = True
    _apply(o, mod)
    o.data.materials.clear()
    o.data.materials.append(material(mat))
    GROUPS[_group].append(o)
    return o


def _prism(pts, a, b, place):
    n = len(pts)
    v = [place(p, a) for p in pts] + [place(p, b) for p in pts]
    f = [tuple(range(n)), tuple(range(n, 2 * n))]
    f += [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)]
    return _raw(v, f)


def side_raw(pts, x0, x1):
    """Silhouette latérale [(z, y)] extrudée entre x0 et x1."""
    return _prism(pts, x0, x1, lambda p, x: (x, p[1], p[0]))


def front_raw(pts, z0, z1):
    """Section de face [(x, y)] extrudée entre z0 et z1."""
    return _prism(pts, z0, z1, lambda p, z: (p[0], p[1], z))


def top_raw(pts, y0, y1):
    """Silhouette de dessus [(x, z)] extrudée entre y0 et y1."""
    return _prism(pts, y0, y1, lambda p, y: (p[0], y, p[1]))


def box_raw(c, s):
    x, y, z = (v / 2 for v in s)
    return front_raw([(c[0] - x, c[1] - y), (c[0] + x, c[1] - y), (c[0] + x, c[1] + y), (c[0] - x, c[1] + y)],
                     c[2] - z, c[2] + z)


def cyl_raw(c, r, length, axis='z', n=32, r2=None):
    r2 = r if r2 is None else r2
    ring = [(math.cos(math.tau * i / n), math.sin(math.tau * i / n)) for i in range(n)]
    h = length / 2

    def at(u, v, w):
        return {'x': (c[0] + w, c[1] + u, c[2] + v), 'y': (c[0] + u, c[1] + w, c[2] + v),
                'z': (c[0] + u, c[1] + v, c[2] + w)}[axis]
    v = [at(a * r, b * r, -h) for a, b in ring] + [at(a * r2, b * r2, h) for a, b in ring]
    f = [tuple(range(n)), tuple(range(n, 2 * n))]
    f += [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)]
    return _raw(v, f)


def lathe_raw(profile, x=0.0, y=0.0, n=40, closed=False):
    """Révolution d'un profil [(z, r)] autour de l'axe du canon ; `closed` pour un anneau creux."""
    v = [(x + r * math.cos(math.tau * i / n), y + r * math.sin(math.tau * i / n), z)
         for z, r in profile for i in range(n)]
    k, f = len(profile), []
    for j in range(k if closed else k - 1):
        a, b = j * n, ((j + 1) % k) * n
        f += [(a + i, a + (i + 1) % n, b + (i + 1) % n, b + i) for i in range(n)]
    if not closed:
        f += [tuple(range(n)), tuple(range((k - 1) * n, k * n))]
    return _raw(v, f)


def loft_raw(sections, n=28):
    """Relie des sections superelliptiques (y, z, demi-largeur, demi-profondeur, exposant, inclinaison)."""
    v = []
    for y, z, hw, hd, e, tilt in sections:
        for i in range(n):
            a = math.tau * i / n
            c, s = math.cos(a), math.sin(a)
            u = math.copysign(abs(c) ** (2 / e), c) * hw
            w = math.copysign(abs(s) ** (2 / e), s) * hd
            v.append((u, y - w * math.sin(tilt), z + w * math.cos(tilt)))
    k = len(sections)
    f = [tuple(range(n)), tuple(range((k - 1) * n, k * n))]
    for j in range(k - 1):
        f += [(j * n + i, j * n + (i + 1) % n, (j + 1) * n + (i + 1) % n, (j + 1) * n + i) for i in range(n)]
    return _raw(v, f)


def side(pts, x0, x1, mat, bevel=0.0008, cuts=(), **k):
    return finish(side_raw(pts, x0, x1), mat, bevel, cuts, **k)


def front(pts, z0, z1, mat, bevel=0.0008, cuts=(), **k):
    return finish(front_raw(pts, z0, z1), mat, bevel, cuts, **k)


def top(pts, y0, y1, mat, bevel=0.0008, cuts=(), **k):
    return finish(top_raw(pts, y0, y1), mat, bevel, cuts, **k)


def box(c, s, mat, bevel=0.0008, cuts=(), **k):
    return finish(box_raw(c, s), mat, bevel, cuts, **k)


def cyl(c, r, length, mat, axis='z', bevel=0.0005, n=32, r2=None, cuts=(), **k):
    return finish(cyl_raw(c, r, length, axis, n, r2), mat, bevel, cuts, **k)


def lathe(profile, mat, x=0.0, y=0.0, bevel=0.0004, n=40, closed=False, cuts=(), **k):
    return finish(lathe_raw(profile, x, y, n, closed), mat, bevel, cuts, **k)


def loft(sections, mat, bevel=0.002, n=28, cuts=(), **k):
    return finish(loft_raw(sections, n), mat, bevel, cuts, **k)


def capsule(cz, cy, length, height, n=8):
    """Contour oblong horizontal (z, y) pour les évents et lumières."""
    r, h = height / 2, length / 2 - height / 2
    return [(cz + h + r * math.cos(t), cy + r * math.sin(t))
            for t in (-math.pi / 2 + math.pi * i / n for i in range(n + 1))] + \
           [(cz - h - r * math.cos(t), cy - r * math.sin(t))
            for t in (-math.pi / 2 + math.pi * i / n for i in range(n + 1))]


def screw(x, y, z, r, mat, sign=1):
    """Tête de vis six pans creux affleurant un flanc."""
    cyl((x, y, z), r, 0.0016, mat, 'x', 0.0003, 20,
        cuts=[cyl_raw((x + sign * 0.0008, y, z), r * 0.5, 0.0012, 'x', 6)])


def text(s, x, y, z, size, mat, sign=-1):
    """Marquage peint sur un flanc (sign=-1 : flanc gauche, lisible depuis la gauche)."""
    cu = bpy.data.curves.new('t', 'FONT')
    cu.body, cu.size, cu.resolution_u = s, size, 2
    o = bpy.data.objects.new('t', cu)
    bpy.context.scene.collection.objects.link(o)
    me = bpy.data.meshes.new_from_object(o)
    bpy.data.objects.remove(o)
    for v in me.vertices:
        u, w = v.co.x, v.co.y
        # Vu de gauche, l'avant de l'arme (-Z) est à gauche ; vu de droite, il est à droite.
        v.co = to_blender((x, y + w, z + u * (1 if sign < 0 else -1)))
    if me.polygons and me.polygons[0].normal.x * sign < 0:
        me.flip_normals()
    o = bpy.data.objects.new('t', me)
    bpy.context.scene.collection.objects.link(o)
    o.data.materials.clear()
    o.data.materials.append(material(mat))
    GROUPS[_group].append(o)


# --- Bake & export ---------------------------------------------------------------------------------

def _join():
    out = []
    for name, objs in GROUPS.items():
        bpy.ops.object.select_all(action='DESELECT')
        for o in objs:
            if not o.data.uv_layers:
                o.data.uv_layers.new(name='UVMap')
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        if len(objs) > 1:
            bpy.ops.object.join()
        o = bpy.context.view_layer.objects.active
        o.name = name
        # Bevy nomme aussi l'entité de la primitive d'après le maillage : un nom distinct évite d'animer la pièce deux fois
        o.data.name = f'{name}_mesh'
        p = to_blender(PIVOTS[name])
        o.data.transform(Matrix.Translation(-p))
        o.location = p
        out.append(o)
    return out


def _bake(objs, size, stem):
    sc = bpy.context.scene
    sc.render.engine = 'CYCLES'
    try:
        prefs = bpy.context.preferences.addons['cycles'].preferences
        prefs.compute_device_type = 'METAL'
        prefs.get_devices()
        for d in prefs.devices:
            d.use = True
        sc.cycles.device = 'GPU'
    except (KeyError, TypeError):
        pass
    sc.cycles.samples = 6
    baked = [o for o in objs if any(m and m.get('passes') for m in o.data.materials)]
    bpy.ops.object.select_all(action='DESELECT')
    for o in baked:
        o.select_set(True)
    bpy.context.view_layer.objects.active = baked[0]
    bpy.ops.object.mode_set(mode='EDIT')
    bpy.ops.mesh.select_all(action='SELECT')
    bpy.ops.uv.smart_project(angle_limit=math.radians(66), island_margin=0.0012, scale_to_bounds=False)
    bpy.ops.object.mode_set(mode='OBJECT')
    # Les matériaux unis n'ont pas de cible de bake : une image poubelle évite l'erreur de Blender.
    trash = bpy.data.images.new('trash', 8, 8)
    used = {m for o in baked for m in o.data.materials if m}
    images = {}
    for tag in ('COLOR', 'ORM', 'NORMAL'):
        img = bpy.data.images.new(f'{stem}_{tag.lower()}', size, size)
        if tag != 'COLOR':
            img.colorspace_settings.name = 'Non-Color'
        for m in used:
            nt = m.node_tree
            if m.get('passes'):
                node = nt.nodes['BAKE_IMG']
                node.image = img
                out = nt.nodes['Material Output'].inputs[0]
                if tag == 'NORMAL':
                    nt.links.new(nt.nodes['Principled BSDF'].outputs[0], out)
                else:
                    nt.links.new(nt.nodes['BAKE_' + tag].outputs[0], nt.nodes['BAKE_EMIT'].inputs[0])
                    nt.links.new(nt.nodes['BAKE_EMIT'].outputs[0], out)
            else:
                node = nt.nodes.get('TRASH') or nt.nodes.new('ShaderNodeTexImage')
                node.name, node.image = 'TRASH', trash
            nt.nodes.active = node
        bpy.ops.object.bake(type='NORMAL' if tag == 'NORMAL' else 'EMIT', margin=6, use_clear=True)
        path = os.path.join(tempfile.mkdtemp(), f'{stem}_{tag.lower()}.jpg')
        sc.render.image_settings.file_format, sc.render.image_settings.quality = 'JPEG', 93
        img.filepath_raw, img.file_format = path, 'JPEG'
        img.save(quality=93)
        file_img = bpy.data.images.load(path)
        file_img.name = f'{stem}_{tag.lower()}'
        if tag != 'COLOR':
            file_img.colorspace_settings.name = 'Non-Color'
        images[tag] = file_img
    for m in used:
        if 'TRASH' in m.node_tree.nodes:
            m.node_tree.nodes.remove(m.node_tree.nodes['TRASH'])

    atlas = bpy.data.materials.new(f'{stem}_PBR')
    atlas.use_nodes, atlas.use_backface_culling = True, True
    nt = atlas.node_tree
    b = nt.nodes['Principled BSDF']
    tex = {}
    for tag, img in images.items():
        tex[tag] = nt.nodes.new('ShaderNodeTexImage')
        tex[tag].image = img
    nt.links.new(tex['COLOR'].outputs[0], b.inputs['Base Color'])
    sep = nt.nodes.new('ShaderNodeSeparateColor')
    nt.links.new(tex['ORM'].outputs[0], sep.inputs[0])
    nt.links.new(sep.outputs[1], b.inputs['Roughness'])
    nt.links.new(sep.outputs[2], b.inputs['Metallic'])
    nm = nt.nodes.new('ShaderNodeNormalMap')
    nt.links.new(tex['NORMAL'].outputs[0], nm.inputs['Color'])
    nt.links.new(nm.outputs[0], b.inputs['Normal'])
    # Groupe reconnu par l'exporteur glTF pour la texture d'occlusion
    ng = bpy.data.node_groups.new('glTF Material Output', 'ShaderNodeTree')
    ng.interface.new_socket('Occlusion', in_out='INPUT', socket_type='NodeSocketFloat')
    gn = nt.nodes.new('ShaderNodeGroup')
    gn.node_tree = ng
    nt.links.new(sep.outputs[0], gn.inputs[0])
    for o in baked:
        for slot in o.material_slots:
            if slot.material and slot.material.get('passes'):
                slot.material = atlas
        _merge_slots(o)


def _merge_slots(o):
    me = o.data
    uniq = []
    for m in me.materials:
        if m not in uniq:
            uniq.append(m)
    remap = [uniq.index(m) for m in me.materials]
    idx = [remap[p.material_index] for p in me.polygons]
    me.materials.clear()
    for m in uniq:
        me.materials.append(m)
    me.polygons.foreach_set('material_index', idx)


def export(path, root, size=2048, bake=True):
    objs = _join()
    stem = os.path.splitext(os.path.basename(path))[0]
    if bake:
        _bake(objs, size, stem)
    empty = bpy.data.objects.new(root, None)
    bpy.context.scene.collection.objects.link(empty)
    for o in objs:
        o.parent = empty
        mod = o.modifiers.new('t', 'TRIANGULATE')
        mod.keep_custom_normals = True
    bpy.ops.export_scene.gltf(filepath=path, export_format='GLB', export_apply=True, export_tangents=bake,
                              export_yup=True, export_image_format='AUTO', export_animations=False)
    print('OK', path, 'verts', sum(len(o.data.vertices) for o in objs), os.path.getsize(path) // 1024, 'Kio')
