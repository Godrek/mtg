#!/usr/bin/env python3
"""Optional asset build. Use collection lookups, not per-card API requests.
Download small scans from Scryfall's image CDN into a static local cache.
No rules definitions are imported, and errors leave the text-card fallback intact.
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
CACHE = ROOT / "web" / ".art-cache"
HEADERS = {"User-Agent": "Godrek-MTG-Goldfish/0.3 (https://github.com/Godrek/mtg)", "Accept": "application/json"}
MAX_IMAGE = 256 * 1024

def key(name):
    return name.strip().lower()

def request(url, body=None, limit=8 * 1024 * 1024):
    headers = dict(HEADERS)
    if body is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=body, headers=headers)
    with urllib.request.urlopen(req, timeout=12) as response:
        raw = response.read(limit + 1)
        if len(raw) > limit:
            raise ValueError("response too large")
        return raw, response.headers.get_content_type()

def image_url(uris):
    url = uris.get("small", "")
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme == "https" and parsed.hostname and parsed.hostname.endswith(".scryfall.io"):
        return url
    return None

def collect(names):
    result = {}
    for i in range(0, len(names), 75):
        batch = names[i:i+75]
        body = json.dumps({"identifiers": [{"name": n} for n in batch]}).encode()
        raw, _ = request("https://api.scryfall.com/cards/collection", body)
        data = json.loads(raw)
        for card in data.get("data", []):
            faces = card.get("card_faces", [])
            front = image_url(card.get("image_uris", {}))
            if not front and faces:
                front = image_url(faces[0].get("image_uris", {}))
            if front:
                result[key(card["name"])] = front
            for face in faces:
                url = image_url(face.get("image_uris", {})) or front
                if url:
                    result[key(face["name"])] = url
        time.sleep(0.2)
    return result

def main():
    names = json.loads(subprocess.check_output(
        ["cargo", "run", "--locked", "--quiet", "--bin", "web_card_names"], cwd=ROOT
    ))
    CACHE.mkdir(parents=True, exist_ok=True)
    index = CACHE / "lookup.json"
    fingerprint = hashlib.sha256(json.dumps(names).encode()).hexdigest()
    previous = {}
    if index.exists():
        try:
            previous = json.loads(index.read_text())
        except (ValueError, OSError):
            pass
    if previous.get("fingerprint") == fingerprint:
        urls = previous.get("urls", {})
    else:
        try:
            urls = collect(names)
            index.write_text(json.dumps({"fingerprint": fingerprint, "urls": urls}))
        except (OSError, ValueError) as exc:
            print("Scryfall lookup stopped:", exc, file=sys.stderr)
            urls = previous.get("urls", {})
    wanted = {key(n) for n in names}
    manifest = {}
    for name in sorted(wanted):
        url = urls.get(name)
        if not url:
            continue
        filename = hashlib.sha256(url.encode()).hexdigest()[:24] + ".jpg"
        path = CACHE / filename
        try:
            if not path.exists():
                raw, mime = request(url, limit=MAX_IMAGE)
                if mime != "image/jpeg" or not raw.startswith(b"\xff\xd8"):
                    raise ValueError("not a JPEG")
                path.write_bytes(raw)
            manifest[name] = filename
        except (OSError, ValueError) as exc:
            print("Artwork fetch stopped:", exc, file=sys.stderr)
            # Do not hammer the service on 429, 403, or network errors.
            break
    # Keep all previously cached valid images even if a request failed.
    for name in sorted(wanted):
        url = urls.get(name)
        if url:
            filename = hashlib.sha256(url.encode()).hexdigest()[:24] + ".jpg"
            if (CACHE / filename).is_file():
                manifest[name] = filename
    (CACHE / "manifest.json").write_text(json.dumps(manifest, sort_keys=True))
    print(f"Cached {len(manifest)} / {len(names)} bundled card scans.")

if __name__ == "__main__":
    main()
