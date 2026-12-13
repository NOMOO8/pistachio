"""Writes what the site's live search looks in: every section of every page, with its text.

`docs/_static/search.js` does the searching, in the browser. The words of
`docs/search-keywords.toml` (what people may call a section that doesn't say so itself) are added
here; a section named there that doesn't exist is a warning, so it fails the build.
"""

import json
import tomllib
from pathlib import Path

from docutils import nodes
from sphinx.application import Sphinx
from sphinx.util import logging

logger = logging.getLogger(__name__)

KEYWORDS = "search-keywords.toml"


def text_of(node: nodes.Node) -> str:
    """The node's words on one line, without the HTML in it (the video cards)."""
    texts = (text for text in node.findall(nodes.Text) if not isinstance(text.parent, nodes.raw))
    return " ".join("".join(text.astext() for text in texts).split())


def blocks(node: nodes.Element):
    """The paragraphs, terms, cells and code of a section, without those of sections in it."""
    for child in node.children:
        if isinstance(child, (nodes.section, nodes.title, nodes.raw, nodes.Invisible)):
            continue
        if isinstance(child, nodes.TextElement):
            yield child
        elif isinstance(child, nodes.Element):
            yield from blocks(child)


def sections(app: Sphinx) -> list[dict]:
    env = app.env
    found = []
    for page in sorted(env.found_docs):
        url = app.builder.get_target_uri(page)
        page_title = text_of(env.titles[page])
        for section in env.get_doctree(page).findall(nodes.section):
            parts = list(blocks(section))
            top = isinstance(section.parent, nodes.document)
            found.append(
                {
                    "url": url if top else f"{url}#{section['ids'][0]}",
                    "page": "" if top else page_title,
                    "title": text_of(section.next_node(nodes.title)),
                    "terms": [text_of(part) for part in parts if isinstance(part, nodes.term)],
                    "text": " ".join(filter(None, map(text_of, parts))),
                }
            )
    return found


def write(app: Sphinx, exception: Exception | None) -> None:
    if exception or app.builder.name != "html":
        return
    found = sections(app)
    by_url = {section["url"]: section for section in found}
    keywords = tomllib.loads((Path(app.srcdir) / KEYWORDS).read_text(encoding="utf-8"))
    for url, words in keywords.items():
        if section := by_url.get(url):
            section["keywords"] = words
        else:
            logger.warning("%s names %s, which is no section of the site", KEYWORDS, url)
    # A script, not JSON: a page opened from the disk may not fetch.
    script = f"DocsSearch.load({json.dumps(found, ensure_ascii=False, separators=(',', ':'))});\n"
    (Path(app.outdir) / "_static" / "search-sections.js").write_text(script, encoding="utf-8")


def setup(app: Sphinx) -> dict:
    app.connect("build-finished", write)
    return {"parallel_read_safe": True, "parallel_write_safe": True}
