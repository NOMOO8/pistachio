#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "safetensors"]
# ///
"""Makes the word vectors the search in Settings finds related sections with.

Usage: uv run script/make-word-vectors.py     (writes crates/settings-search/assets/words.bin)

The vectors are those of minishlab/blink-8M (MIT), a "static embedding" model: one vector per
word or piece of a word, and no network to run. Its 29 MB become 3 MB: the pieces the search
can meet (a-z and digits), the 192 directions that say the most, and 4 bits for each number.

The file: the magic "WORDS1\0\0", the number of pieces and of dimensions (u32, little-endian as
all of it), where each piece ends in the text (u32 each), the pieces' text (sorted by bytes; "##"
starts one that continues a word), their lengths (u8, 255 is the longest vector), and their
directions (two numbers of 4 bits to a byte, the low half first, each plus 8).
"""

import hashlib
import json
import re
import struct
import urllib.request
from pathlib import Path

import numpy as np
from safetensors.numpy import load

MODEL = "https://huggingface.co/minishlab/blink-8M/resolve/ba7762055430a762ddaa820f27ce1595a8832783/"
SHA256 = {
    "model.safetensors": "9fb42e7cbc2991e70d8b0e617d5cd51a6f8acbef733a1c7ef86b458917ea870c",
    "tokenizer.json": "37cd76732f3877bd1863b9dbc209984ebd70f8361e4e322f8d06426848e0ced1",
}
DIMENSIONS = 192
OUT = Path(__file__).resolve().parent.parent / "crates/settings-search/assets/words.bin"


def fetch(name: str) -> bytes:
    with urllib.request.urlopen(MODEL + name) as response:
        data = response.read()
    found = hashlib.sha256(data).hexdigest()
    if found != SHA256[name]:
        raise SystemExit(f"{name} is not the pinned file: {found}")
    return data


def main() -> None:
    tensors = load(fetch("model.safetensors"))
    vocabulary = json.loads(fetch("tokenizer.json"))["model"]["vocab"]
    pieces = sorted(
        (piece.encode(), index)
        for piece, index in vocabulary.items()
        if re.fullmatch(r"(##)?[a-z0-9]+", piece)
    )
    ids = np.array([index for _, index in pieces])
    rows = tensors["mapping"][ids] if "mapping" in tensors else ids
    vectors = tensors["embeddings"][rows].astype(np.float64)
    if "weights" in tensors:
        vectors *= tensors["weights"][ids][:, None]
    _, _, directions = np.linalg.svd(vectors, full_matrices=False)
    vectors = vectors @ directions[:DIMENSIONS].T
    # Turned at random, so that every number says about as much: 4 bits suit them all.
    turn, _ = np.linalg.qr(np.random.default_rng(1).normal(size=(DIMENSIONS, DIMENSIONS)))
    vectors = vectors @ turn
    lengths = np.linalg.norm(vectors, axis=1) + 1e-9
    units = vectors / lengths[:, None]
    codes = np.clip(np.round(units * np.sqrt(DIMENSIONS) / 0.335), -7, 7).astype(int) + 8

    ends = np.cumsum([len(piece) for piece, _ in pieces]).astype("<u4")
    with OUT.open("wb") as out:
        out.write(b"WORDS1\0\0" + struct.pack("<II", len(pieces), DIMENSIONS))
        out.write(ends.tobytes())
        out.write(b"".join(piece for piece, _ in pieces))
        out.write(np.clip(np.round(lengths / lengths.max() * 255), 1, 255).astype(np.uint8).tobytes())
        out.write((codes[:, ::2] | codes[:, 1::2] << 4).astype(np.uint8).tobytes())
    print(f"{OUT}: {len(pieces)} pieces, {OUT.stat().st_size / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
