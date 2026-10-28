#!/usr/bin/env python3
"""Export the game's Items SpriteAtlas exactly as SpriteManager.Get(TechType) resolves it.

AssetStudio handles SpriteAtlas render-data lookup, atlas crop, packing rotation and
Unity's bottom-left texture coordinates. No texture-name guessing is used.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import shutil
import struct
import subprocess
import xml.etree.ElementTree as ET
from PIL import Image


def atlas_dependencies(catalog, atlas='Items'):
    """Resolve bundled atlas dependencies from Unity Addressables' serialized tables."""
    ids = catalog['m_InternalIds']
    entries = base64.b64decode(catalog['m_EntryDataString'])
    buckets = base64.b64decode(catalog['m_BucketDataString'])
    count = struct.unpack_from('<i', entries)[0]
    if count < 0 or len(entries) != 4 + count * 28:
        raise ValueError('Invalid Addressables entry table')
    rows = [struct.unpack_from('<7i', entries, 4 + i * 28) for i in range(count)]
    bucket_count = struct.unpack_from('<i', buckets)[0]
    links, offset = [], 4
    for _ in range(bucket_count):
        _, length = struct.unpack_from('<2i', buckets, offset)
        if length < 0 or offset + 8 + 4 * length > len(buckets):
            raise ValueError('Invalid Addressables bucket')
        links.append(struct.unpack_from('<' + str(length) + 'i', buckets, offset + 8))
        offset += 8 + 4 * length
    matches = [row for row in rows if ids[row[0]].lower().endswith('/' + atlas.lower() + '.spriteatlas')]
    if len(matches) != 1:
        raise ValueError('Expected one Items SpriteAtlas catalog entry')
    dep = matches[0][2]
    if not 0 <= dep < len(links):
        raise ValueError('Items atlas has no dependency bucket')
    result = []
    for index in links[dep]:
        name = Path(ids[rows[index][0]]).name
        if not name.endswith('.bundle') or name in ('.', '..'):
            raise ValueError('Atlas dependency is not a bundle')
        result.append(name)
    return sorted(set(result))


def sprite_index(folder, dumps=None):
    result = {}
    for asset in ET.parse(folder / 'assets.xml').getroot().findall('Asset'):
        if asset.findtext('Type') != 'Sprite':
            continue
        # Match the atlas identity used by SpriteManager, never a same-name
        # decoration or encyclopedia Sprite from a different atlas.
        name, path_id = asset.findtext('Name'), asset.findtext('PathID')
        if dumps is None:
            belongs = asset.findtext('Container', '').lower().endswith('/items.spriteatlas')
        else:
            sprite = json.loads((dumps / f'{name} @{path_id}.txt').read_text(encoding='utf-8-sig'))
            belongs = sprite.get('m_AtlasTags') == ['Items']
        if not belongs:
            continue
        if not name or not path_id or '/' in name or '\\' in name:
            raise ValueError('Invalid Sprite identity')
        key = name.casefold()
        if key in result:
            raise ValueError('Ambiguous Items Sprite: ' + name)
        result[key] = folder / f'{name} @{path_id}.png'
    if not result:
        raise ValueError('No Items SpriteAtlas sprites exported')
    return result


# Attach only successfully exported images; recipes must remain usable when an icon is unavailable.
def attach_icons(recipes, exported, output, dumps=None):
    index = sprite_index(exported, dumps)
    destination = output / 'crafting-icons'
    destination.mkdir(parents=True, exist_ok=True)
    missing = []
    for item in recipes:
        item.pop('icon', None)
        source = index.get(item['tech_type'].casefold())
        if source is None:
            missing.append(item['tech_type'])
            continue  # Some deprecated TechTypes genuinely have no game icon.
        if not source.is_file():
            raise ValueError('Sprite PNG missing: ' + str(source))
        with Image.open(source) as image:
            if image.format != 'PNG' or max(image.size) > 2048 or min(image.size) < 1:
                raise ValueError('Invalid exported icon')
            image.load()
            pixels = image.convert('RGBA')
            if pixels.getbbox() is None:
                raise ValueError('Empty icon: ' + item['tech_type'])
            name = hashlib.sha256(source.read_bytes()).hexdigest() + '.png'
            pixels.save(destination / name)
        item['icon'] = 'crafting-icons/' + name
    return missing


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['game', 'tool-config', 'recipes', 'output', 'work']:
        p.add_argument('--' + name, type=Path, required=True)
    a = p.parse_args()
    config = json.loads(a.tool_config.read_text(encoding='utf-8-sig'))
    aa = a.game / 'StreamingAssets/aa'
    catalog = json.loads((aa / 'catalog.json').read_text(encoding='utf-8-sig'))
    names = atlas_dependencies(catalog)
    stages = a.work / 'bundles'
    exported = a.work / 'sprites'
    stages.mkdir(parents=True, exist_ok=True)
    # An isolated dependency set prevents unrelated same-name sprites being loaded.
    for old in stages.glob('*.bundle'):
        old.unlink()
    for name in names:
        files = list(aa.glob('Standalone*/' + name))
        if len(files) != 1:
            raise ValueError('Missing or ambiguous atlas dependency: ' + name)
        shutil.copy2(files[0], stages / name)
    exported.mkdir(parents=True, exist_ok=True)
    subprocess.run([config['dotnet'], config['assetstudio'], str(stages), '-o', str(exported),
                    '-t', 'sprite', '-f', 'assetName_pathID', '-g', 'none', '-r',
                    '--export-asset-list', 'xml'], check=True)
    dumps = a.work / 'sprite-data'
    subprocess.run([config['dotnet'], config['assetstudio'], str(stages), '-o', str(dumps),
                    '-m', 'dump', '-t', 'sprite', '-f', 'assetName_pathID', '-g', 'none', '-r'], check=True)
    recipes = json.loads(a.recipes.read_text(encoding='utf-8-sig'))
    missing = attach_icons(recipes, exported, a.output, dumps)
    if not any(item.get('icon') for item in recipes):
        raise ValueError('No recipe icons matched the game Items atlas')
    a.recipes.write_text(json.dumps(recipes, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(dict(event='crafting-icons', icons=sum('icon' in i for i in recipes), missing=missing)))


if __name__ == '__main__':
    main()
