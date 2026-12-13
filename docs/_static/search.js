// The site's search: results while typing, in place of the page. It all happens in the browser,
// in the sections docs/_ext/live_search.py writes to search-sections.js, which is loaded when
// the search field is first used.

(() => {
  "use strict";

  // ---- Finding ----

  // Words that say nothing about what is looked for, when others do.
  const FILLER = new Set(
    ("a an and are as at be by can do does for from get how i if in is it its me my not of on or " +
      "should so that the them then they this to want was what when where which who why will " +
      "with you your pistachio").split(" "),
  );
  // What a match is worth, by where it is.
  const TITLE = 10, KEYWORD = 8, TERM = 6, PAGE = 5, TEXT = 1;
  // Results worth less than this part of the best one are left out.
  const LEAST = 0.12;

  const plain = (text) => text.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "");
  const WORD = /[\p{L}\p{N}]+/gu;
  const split = (text) => plain(text).match(WORD) ?? [];
  // "installing" and "installed" are "install" to the search.
  const stem = (word) =>
    word.length > 4 ? word.replace(/(ations?|ing|ions?|ers?|ed|es|s)$/, "") : word.replace(/s$/, "");

  // Whether one letter is wrong, missing or too many, or two are swapped.
  const oneTypoApart = (a, b) => {
    if (Math.abs(a.length - b.length) > 1) return false;
    let same = 0;
    while (same < a.length && a[same] === b[same]) same++;
    const [x, y] = [a.slice(same), b.slice(same)];
    return (
      x.slice(1) === y.slice(1) ||
      x.slice(1) === y ||
      x === y.slice(1) ||
      (x.length > 1 && x[0] === y[1] && x[1] === y[0] && x.slice(2) === y.slice(2))
    );
  };

  class Index {
    constructor(sections) {
      this.sections = sections;
      this.places = sections.map((section) => [
        [split(section.title), TITLE],
        [split((section.keywords ?? []).join(" ")), KEYWORD],
        [split(section.terms.join(" ")), TERM],
        // A page is its own page, so that it comes before its sections.
        [split(section.page || section.title), PAGE],
        [split(section.text), TEXT],
      ]);
      this.words = new Set(this.places.flat().flatMap(([words]) => words));
      this.length =
        this.places.reduce((sum, places) => sum + places.at(-1)[0].length, 0) / sections.length;
    }

    // The site's words that `word` may mean, each with how surely.
    meanings(word) {
      const found = new Map();
      const root = stem(word);
      for (const known of this.words) {
        if (known === word) found.set(known, 1);
        else if (root.length > 2 && stem(known) === root) found.set(known, 0.8);
        else if (known.startsWith(word)) found.set(known, 0.7);
      }
      if (!found.size && word.length > 3) {
        for (const known of this.words) {
          // Also the start of a longer word, for one that is still being typed.
          const start = known.slice(0, word.length);
          if (oneTypoApart(word, known) || oneTypoApart(word, start)) found.set(known, 0.5);
        }
      }
      return found;
    }

    // What matches `query`, the best first: `{ section, words }` with the site's words it means.
    search(query) {
      let asked = [...new Set(split(query))];
      if (asked.some((word) => !FILLER.has(word))) asked = asked.filter((word) => !FILLER.has(word));
      if (!asked.length) return [];
      const meanings = asked.map((word) => this.meanings(word));
      const phrase = asked.join(" ");

      const points = meanings.map((found) => this.places.map((places) => this.points(places, found)));
      // A word that few sections have says more.
      const weights = points.map((all) => {
        const having = all.filter((points) => points > 0).length;
        return Math.log(1 + (all.length - having + 0.5) / (having + 0.5));
      });
      const results = [];
      this.sections.forEach((section, index) => {
        const each = points.map((all) => all[index]);
        const having = each.filter((points) => points > 0).length;
        if (!having) return;
        let score = each.reduce((sum, points, word) => sum + points * weights[word], 0);
        // Having all the words counts for more than having one of them often.
        score *= (having / asked.length) ** 3;
        if (this.places[index][0][0].join(" ") === phrase) score *= 1.5;
        results.push({ section, score });
      });
      results.sort((a, b) => b.score - a.score);
      const words = new Set(meanings.flatMap((found) => [...found.keys()]));
      return results
        .filter((result) => result.score >= results[0].score * LEAST)
        .map(({ section }) => ({ section, words, asked }));
    }

    points(places, meanings) {
      let sum = 0;
      for (const [words, worth] of places) {
        let best = 0, count = 0;
        for (const word of words) {
          const sure = meanings.get(word);
          if (!sure) continue;
          best = Math.max(best, sure);
          count += sure;
        }
        if (!count) continue;
        sum +=
          worth === TEXT
            ? // More often is better, but less and less so, and in a long text it means less (BM25).
              (2.2 * count) / (count + 1.2 * (0.25 + (0.75 * words.length) / this.length))
            : // The whole of a short title is better than one word of a long one.
              worth * best * (worth === TITLE ? 1 + 1 / words.length : 1);
      }
      return sum;
    }
  }

  // `text` in pieces, each `[piece, whether it matched]`.
  const marked = (text, { words, asked }) => {
    const pieces = [];
    let done = 0;
    for (const match of text.matchAll(WORD)) {
      const word = plain(match[0]);
      if (!words.has(word)) continue;
      // Only what was typed of a longer word.
      const typed = asked.find((ask) => word.startsWith(ask));
      const end = match.index + (typed ? typed.length : match[0].length);
      pieces.push([text.slice(done, match.index), false], [text.slice(match.index, end), true]);
      done = end;
    }
    pieces.push([text.slice(done), false]);
    return pieces.filter(([piece]) => piece);
  };

  // The line under a title: how the section starts, or, when the title doesn't say why it was
  // found, the sentence with most of the words.
  const excerpt = ({ section, words, asked }) => {
    const title = split(section.title).filter((word) => words.has(word));
    if (title.length >= asked.length) return section.text.slice(0, 300);
    let best = "", most = 0;
    const sentences = section.text.match(/.+?(?:[.!?:](?=\s)|$)/g) ?? [];
    let rest = 0;
    for (const sentence of sentences) {
      const count = new Set(split(sentence).filter((word) => words.has(word))).size;
      if (count > most) [best, most] = [section.text.slice(rest).trim(), count];
      rest += sentence.length;
    }
    if (!most) return section.text.slice(0, 300);
    // A match far into it would be cut off.
    const at = [...best.matchAll(WORD)].find((match) => words.has(plain(match[0]))).index;
    const from = at > 50 ? best.indexOf(" ", at - 40) + 1 : 0;
    return (from ? "… " : "") + best.slice(from, from + 300);
  };

  if (typeof module !== "undefined") {
    module.exports = { Index, excerpt, marked };
    return;
  }

  // ---- Showing ----

  let index, results = [], selected = 0, scrolled = 0;
  const root = document.documentElement.dataset.content_root ?? "./";
  const phone = matchMedia("(max-width: 63em)");
  const make = (tag, className, ...children) => {
    const element = document.createElement(tag);
    if (className) element.className = className;
    element.append(...children);
    return element;
  };
  const withMarks = (text, result) =>
    marked(text, result).map(([piece, matched]) => (matched ? make("mark", "", piece) : piece));

  window.DocsSearch = {
    load(sections) {
      index = new Index(sections);
      update();
    },
  };

  let field, list, status, options;

  const loadSections = () => {
    if (document.getElementById("docs-search-sections")) return;
    const script = make("script");
    script.id = "docs-search-sections";
    script.src = `${root}_static/search-sections.js`;
    document.head.append(script);
  };

  const place = () => {
    // On a phone the menu covers the page: the results take the place of its links.
    if (phone.matches) document.querySelector(".sidebar-tree").before(list);
    else document.getElementById("furo-main-content").before(list);
  };

  // On a phone the page stays where it is, below the menu.
  const scrollPage = (top) => {
    if (!phone.matches) scrollTo({ top, behavior: "instant" });
  };

  const row = (result, number) => {
    const { section } = result;
    const link = make(
      "a",
      "docs-search-result",
      make(
        "span",
        "docs-search-title",
        make("b", "", ...withMarks(section.title, result)),
        make("small", "", section.page || "Page"),
      ),
      make("span", "docs-search-line", ...withMarks(excerpt(result), result)),
    );
    link.href = root + section.url;
    link.id = `docs-search-${number}`;
    link.setAttribute("role", "option");
    return link;
  };

  const select = (number, scroll) => {
    options.children[selected]?.setAttribute("aria-selected", "false");
    selected = number;
    const link = options.children[selected];
    link?.setAttribute("aria-selected", "true");
    if (link) field.setAttribute("aria-activedescendant", link.id);
    else field.removeAttribute("aria-activedescendant");
    if (scroll) link?.scrollIntoView({ block: "nearest" });
  };

  const update = () => {
    const query = field.value.trim();
    if (query) loadSections();
    const searching = Boolean(query && index);
    const was = document.body.classList.contains("docs-searching");
    if (searching && !was) scrolled = scrollY;
    document.body.classList.toggle("docs-searching", searching);
    field.setAttribute("aria-expanded", String(searching));
    // The address has the search, so that going back from a result shows the results again.
    const address = new URL(location.href);
    if (query) address.searchParams.set("q", query);
    else address.searchParams.delete("q");
    if (address.href !== location.href) history.replaceState(history.state, "", address);
    if (!searching) {
      if (was) scrollPage(scrolled);
      return;
    }
    results = index.search(query);
    const count = results.length;
    status.textContent = count ? `${count} ${count === 1 ? "result" : "results"}` : "Nothing found";
    options.replaceChildren(...results.map(row));
    select(0);
    scrollPage(0);
  };

  const keys = (event) => {
    if (event.key === "Escape" && field.value) {
      field.value = "";
      update();
    } else if (event.key === "ArrowDown" && results.length) {
      select(Math.min(selected + 1, results.length - 1), true);
    } else if (event.key === "ArrowUp" && results.length) {
      select(Math.max(selected - 1, 0), true);
    } else {
      return;
    }
    event.preventDefault();
  };

  const start = () => {
    field = document.querySelector(".sidebar-search");
    if (!field) return;
    status = make("p", "docs-search-count");
    status.setAttribute("role", "status");
    options = make("div");
    options.id = "docs-search-options";
    options.setAttribute("role", "listbox");
    options.setAttribute("aria-label", "Search results");
    list = make("div", "docs-search", status, options);
    place();
    phone.addEventListener("change", place);

    field.autocomplete = "off";
    field.setAttribute("role", "combobox");
    field.setAttribute("aria-controls", options.id);
    field.setAttribute("aria-expanded", "false");
    field.addEventListener("focus", loadSections);
    field.addEventListener("input", update);
    field.addEventListener("keydown", keys);
    field.form.addEventListener("submit", (event) => {
      event.preventDefault();
      if (document.body.classList.contains("docs-searching")) options.children[selected]?.click();
    });
    // A link to a search, or the way back to one.
    const query = new URLSearchParams(location.search).get("q");
    if (query) {
      field.value = query;
      if (phone.matches) document.getElementById("__navigation").checked = true;
      update();
    }
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();
