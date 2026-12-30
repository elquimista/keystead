// Keystead's website: theme, menu, motion, copy buttons, tabs and the docs' search.
// Everything here only adds to pages that work without it.
(function () {
  "use strict";
  window.keysteadReady = true;

  var root = document.documentElement;
  var body = document.body;
  var reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  var isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
  var isWindows = /Win/.test(navigator.platform || navigator.userAgent);
  var siteRoot = root.getAttribute("data-root") || "./";

  function store(key, value) {
    try {
      if (value === null) localStorage.removeItem(key);
      else localStorage.setItem(key, value);
    } catch (e) {}
  }
  function stored(key) {
    try { return localStorage.getItem(key); } catch (e) { return null; }
  }

  // ------------------------------------------------------------------ Theme

  var themeButton = document.querySelector("[data-theme-button]");
  var labels = { auto: "Theme: match the system", light: "Theme: light", dark: "Theme: dark" };
  function showTheme(mode) {
    if (!themeButton) return;
    themeButton.setAttribute("data-mode", mode);
    themeButton.setAttribute("aria-label", labels[mode] + ". Click to change.");
    themeButton.title = labels[mode];
  }
  showTheme(root.getAttribute("data-theme") || "auto");
  if (themeButton) {
    themeButton.addEventListener("click", function () {
      var current = root.getAttribute("data-theme") || "auto";
      var next = { auto: "light", light: "dark", dark: "auto" }[current];
      if (next === "auto") root.removeAttribute("data-theme");
      else root.setAttribute("data-theme", next);
      store("keystead-theme", next === "auto" ? null : next);
      showTheme(next);
    });
  }

  // ------------------------------------------------------------------ Masthead and menu

  function onScroll() { body.classList.toggle("scrolled", window.scrollY > 4); }
  onScroll();
  window.addEventListener("scroll", onScroll, { passive: true });

  var menuButton = document.querySelector("[data-menu-button]");
  var drawer = document.getElementById("drawer");
  function setMenu(open) {
    if (!menuButton || !drawer) return;
    body.classList.toggle("nav-open", open);
    menuButton.setAttribute("aria-expanded", String(open));
    menuButton.setAttribute("aria-label", open ? "Close menu" : "Menu");
    if (open) {
      drawer.hidden = false;
      var current = drawer.querySelector('[aria-current="page"]');
      if (current) current.scrollIntoView({ block: "nearest" });
    } else {
      drawer.hidden = true;
    }
  }
  if (menuButton) {
    menuButton.addEventListener("click", function () { setMenu(!body.classList.contains("nav-open")); });
    drawer.addEventListener("click", function (event) { if (event.target.closest("a")) setMenu(false); });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && body.classList.contains("nav-open")) { setMenu(false); menuButton.focus(); }
    });
    window.matchMedia("(min-width: 901px)").addEventListener("change", function (m) { if (m.matches) setMenu(false); });
  }

  // The top bar's link for the section you're in: the most specific one wins, as Quick
  // start and Deploy are inside Docs.
  var best = null, bestLength = 0;
  document.querySelectorAll(".topnav a").forEach(function (link) {
    var target = new URL(link.href, location.href).pathname;
    if (target.length > 1 && location.pathname.indexOf(target) === 0 && target.length > bestLength) {
      best = link;
      bestLength = target.length;
    }
  });
  if (best) best.setAttribute("aria-current", "page");

  // ------------------------------------------------------------------ Motion

  // Sections fade in as they come into view. A jump (an anchor, End, a fast fling) can pass
  // the observer by, so anything already above the bottom of the window shows too.
  var revealed = Array.prototype.slice.call(document.querySelectorAll("[data-reveal]"));
  var show = function (el) { el.classList.add("is-visible"); };
  if ("IntersectionObserver" in window && !reduceMotion.matches) {
    var revealer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) { show(entry.target); revealer.unobserve(entry.target); }
      });
    }, { rootMargin: "0px 0px -8% 0px", threshold: 0.08 });
    revealed.forEach(function (el) { revealer.observe(el); });
    var lastCheck = 0;
    var catchUp = function () {
      var now = Date.now();
      if (now - lastCheck < 100) return;
      lastCheck = now;
      revealed = revealed.filter(function (el) {
        if (el.getBoundingClientRect().top < window.innerHeight * 0.9) { show(el); revealer.unobserve(el); return false; }
        return true;
      });
      if (!revealed.length) window.removeEventListener("scroll", catchUp);
    };
    window.addEventListener("scroll", catchUp, { passive: true });
    window.addEventListener("load", catchUp);
  } else {
    revealed.forEach(show);
  }

  // The keys jingle when the mark is clicked or touched.
  var jingle = document.querySelector("[data-jingle]");
  if (jingle) {
    var mark = jingle.querySelector(".hero-mark");
    var ring = function () {
      if (reduceMotion.matches || !mark) return;
      mark.classList.remove("jingle");
      void mark.getBoundingClientRect();
      mark.classList.add("jingle");
    };
    jingle.addEventListener("click", ring);
    if (mark) mark.addEventListener("animationend", function (e) {
      if (e.animationName.indexOf("jingle") === 0) mark.classList.remove("jingle");
    });
  }

  // The home page's keystrokes light up in turn while they're on screen.
  var keysDemo = document.querySelector("[data-keys-demo]");
  if (keysDemo && !reduceMotion.matches && "IntersectionObserver" in window) {
    var keys = Array.prototype.slice.call(keysDemo.querySelectorAll("kbd"));
    if (!isMac) {
      var mod = keysDemo.querySelector(".mac-only");
      if (mod) mod.innerHTML = "<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Space</kbd>";
      keys = Array.prototype.slice.call(keysDemo.querySelectorAll("kbd"));
      keys[keys.length - 1].textContent = "Enter";
    }
    var step = 0, timer = null;
    var groups = [keys.slice(0, 3), [keys[3]], [keys[4]], [keys[5]], [keys[6]], [keys[7]], []];
    var tick = function () {
      keys.forEach(function (k) { k.classList.remove("on"); });
      (groups[step % groups.length] || []).forEach(function (k) { k.classList.add("on"); });
      step++;
      timer = setTimeout(tick, step % groups.length === 0 ? 1400 : 420);
    };
    new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting && !timer) tick();
        else if (!entry.isIntersecting && timer) { clearTimeout(timer); timer = null; }
      });
    }).observe(keysDemo);
  }

  // ------------------------------------------------------------------ Shortcut labels

  if (!isMac) document.querySelectorAll("[data-mod]").forEach(function (el) { el.textContent = "Ctrl "; });

  // ------------------------------------------------------------------ Copy buttons on code

  var copyIcon = '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.6"/><path d="M10.5 5.5V4a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5"/></svg>';
  var doneIcon = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m3.5 8.5 3 3 6-7"/></svg>';
  document.querySelectorAll(".code").forEach(function (block) {
    if (block.getAttribute("data-lang") === "text" || !navigator.clipboard) return;
    var button = document.createElement("button");
    button.type = "button";
    button.className = "code-copy";
    button.innerHTML = copyIcon + "<span>Copy</span>";
    button.setAttribute("aria-label", "Copy this code");
    button.addEventListener("click", function () {
      var text = block.querySelector("pre").innerText.replace(/\n$/, "");
      navigator.clipboard.writeText(text).then(function () {
        button.classList.add("done");
        button.innerHTML = doneIcon + "<span>Copied</span>";
        setTimeout(function () {
          button.classList.remove("done");
          button.innerHTML = copyIcon + "<span>Copy</span>";
        }, 1600);
      });
    });
    block.appendChild(button);
  });

  // ------------------------------------------------------------------ Tabs

  // Picking Mac, Windows or the command line in one set of tabs picks it in every set, and in
  // every pair of pictures, and the next page remembers. Until you pick, Windows PCs see
  // Windows first.
  var platform = stored("keystead-platform") || (isWindows ? "Windows" : null);
  var tabSets = document.querySelectorAll("[data-tabs], [data-pair]");
  function selectTab(set, index, focus) {
    var buttons = set.querySelectorAll('[role="tab"]');
    var panes = set.querySelectorAll('[role="tabpanel"]');
    buttons.forEach(function (b, i) {
      var on = i === index;
      b.setAttribute("aria-selected", String(on));
      b.tabIndex = on ? 0 : -1;
      panes[i].hidden = !on;
    });
    if (focus) buttons[index].focus();
  }
  function selectPlatform(label) {
    tabSets.forEach(function (set) {
      var buttons = Array.prototype.slice.call(set.querySelectorAll('[role="tab"]'));
      var i = buttons.findIndex(function (b) { return b.textContent.trim() === label; });
      if (i >= 0) selectTab(set, i, false);
    });
    if (window.keysteadShowcase && (label === "Mac" || label === "Windows")) window.keysteadShowcase(label);
  }
  tabSets.forEach(function (set) {
    var list = set.querySelector('[role="tablist"]');
    if (list) list.hidden = false;
    var buttons = Array.prototype.slice.call(set.querySelectorAll('[role="tab"]'));
    selectTab(set, 0, false);
    buttons.forEach(function (button, i) {
      button.addEventListener("click", function () {
        var label = button.textContent.trim();
        var top = set.getBoundingClientRect().top;
        selectPlatform(label);
        // Keep the set that was clicked where it was, as others above it change height.
        window.scrollBy(0, set.getBoundingClientRect().top - top);
        store("keystead-platform", label);
      });
      button.addEventListener("keydown", function (event) {
        var n = buttons.length, next = null;
        if (event.key === "ArrowRight") next = (i + 1) % n;
        else if (event.key === "ArrowLeft") next = (i - 1 + n) % n;
        else if (event.key === "Home") next = 0;
        else if (event.key === "End") next = n - 1;
        if (next !== null) { event.preventDefault(); selectTab(set, next, true); }
      });
    });
  });

  // The home page's Mac and Windows pictures.
  var switcher = document.querySelector("[data-switch]");
  if (switcher) {
    switcher.hidden = false;
    var sButtons = Array.prototype.slice.call(switcher.querySelectorAll('[role="tab"]'));
    var showPicture = function (index, focus) {
      sButtons.forEach(function (b, i) {
        var on = i === index;
        b.setAttribute("aria-selected", String(on));
        b.tabIndex = on ? 0 : -1;
        document.getElementById(b.getAttribute("aria-controls")).hidden = !on;
      });
      if (focus) sButtons[index].focus();
    };
    window.keysteadShowcase = function (label) { showPicture(label === "Windows" ? 1 : 0, false); };
    sButtons.forEach(function (b, i) {
      b.addEventListener("click", function () {
        showPicture(i, false);
        store("keystead-platform", b.textContent.trim());
      });
      b.addEventListener("keydown", function (event) {
        if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
          event.preventDefault();
          showPicture(1 - i, true);
        }
      });
    });
  }
  if (platform) selectPlatform(platform);

  // ------------------------------------------------------------------ Downloads

  // The Windows button gets the x64 installer, unless the browser says this PC has an ARM
  // processor (Edge and Chrome can; others don't say, and the page lists the ARM64 one).
  var armButtons = document.querySelectorAll("[data-arm64]");
  if (armButtons.length && isWindows && navigator.userAgentData && navigator.userAgentData.getHighEntropyValues) {
    navigator.userAgentData.getHighEntropyValues(["architecture"]).then(function (ua) {
      if (ua.architecture !== "arm") return;
      armButtons.forEach(function (button) {
        button.href = button.getAttribute("data-arm64");
        var arch = button.querySelector(".arch");
        if (arch) arch.textContent = "ARM64";
      });
    }, function () {});
  }

  // ------------------------------------------------------------------ On this page

  var tocLinks = Array.prototype.slice.call(document.querySelectorAll(".toc a"));
  if (tocLinks.length) {
    var tocHeadings = tocLinks.map(function (a) { return document.getElementById(decodeURIComponent(a.hash.slice(1))); });
    var tocFrame = 0;
    var markToc = function () {
      tocFrame = 0;
      var current = -1;
      for (var i = 0; i < tocHeadings.length; i++) {
        if (tocHeadings[i] && tocHeadings[i].getBoundingClientRect().top < window.innerHeight * 0.3) current = i;
      }
      // At the very end of the page, the last heading is the one you're reading.
      if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2) current = tocHeadings.length - 1;
      tocLinks.forEach(function (a, i) { a.classList.toggle("active", i === current); });
    };
    window.addEventListener("scroll", function () { if (!tocFrame) tocFrame = requestAnimationFrame(markToc); }, { passive: true });
    markToc();
  }

  // ------------------------------------------------------------------ Search

  var dialog = document.querySelector("[data-search]");
  var input = document.querySelector("[data-search-input]");
  var list = document.querySelector("[data-search-results]");
  var index = null, results = [], picked = 0;

  var featured = ["docs/quick-start/", "docs/server/production/", "docs/server/backups/", "docs/team/invite/",
    "docs/account/recovery-kit/", "docs/apps/mac/", "docs/apps/windows/", "docs/apps/updates/"];

  function load() {
    if (index) return Promise.resolve(index);
    return fetch(siteRoot + "search.json").then(function (r) { return r.json(); }).then(function (data) {
      index = data.map(function (e) { e.lower = e.t.toLowerCase(); e.body = (e.x || "").toLowerCase(); return e; });
      return index;
    });
  }

  // As Keystead's quick search: every word as typed first, closest first; then letters
  // spread out in order ("bkp" finds Backups), preferring the starts of words.
  function score(entry, query) {
    var text = entry.lower;
    var words = query.split(/\s+/).filter(Boolean);
    var allWords = words.every(function (w) { return text.indexOf(w) >= 0; });
    if (allWords) {
      var pos = text.indexOf(words[0]);
      var start = pos === 0 ? 40 : /[\s\-/(]/.test(text[pos - 1]) ? 25 : 0;
      return { s: 1000 + start - pos - text.length * 0.2 + (entry.h ? 0 : 30), hits: substringHits(text, words) };
    }
    if (words.length === 1) {
      var fuzzy = spread(text, words[0]);
      if (fuzzy) return { s: 500 + fuzzy.s + (entry.h ? 0 : 30), hits: fuzzy.hits };
    }
    // Then the words anywhere in the section's text, with a snippet around the first.
    if (entry.body && words.every(function (w) { return entry.body.indexOf(w) >= 0; })) {
      var at = entry.body.indexOf(words.join(" "));
      var phrase = at >= 0;
      if (!phrase) at = entry.body.indexOf(words[0]);
      return { s: 100 + (phrase ? 60 : 0) - at * 0.01 + (entry.h ? 10 : 0), hits: [], snippet: snippet(entry.x, at, words) };
    }
    return null;
  }
  // Letters spread out in order ("bkp" finds Backups), preferring the starts of words.
  function spread(text, q) {
    var hits = [], i = 0, gaps = 0, starts = 0, last = -1;
    for (var k = 0; k < q.length; k++) {
      var found = -1;
      for (var j = i; j < text.length; j++) {
        if (text[j] === q[k] && (j === 0 || /[\s\-/(]/.test(text[j - 1]))) { found = j; break; }
        if (text[j] === q[k] && found < 0) found = j;
        if (found >= 0 && j - found > 12) break;
      }
      if (found < 0) return null;
      if (found === 0 || /[\s\-/(]/.test(text[found - 1])) starts++;
      if (last >= 0) gaps += found - last - 1;
      hits.push(found);
      last = found;
      i = found + 1;
    }
    return { s: starts * 20 - gaps * 2 - text.length * 0.2, hits: hits };
  }
  function snippet(text, at, words) {
    var from = Math.max(0, at - 40), to = Math.min(text.length, at + 110);
    while (from > 0 && text[from - 1] !== " ") from--;
    var part = (from > 0 ? "…" : "") + text.slice(from, to) + (to < text.length ? "…" : "");
    var out = escapeHtml(part);
    words.forEach(function (w) {
      out = out.replace(new RegExp("(" + w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + ")", "gi"), "<b>$1</b>");
    });
    return out;
  }
  function substringHits(text, words) {
    var hits = [];
    words.forEach(function (w) {
      var p = text.indexOf(w);
      for (var n = 0; n < w.length; n++) hits.push(p + n);
    });
    return hits;
  }
  function escapeHtml(s) {
    return s.replace(/[&<>"]/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]; });
  }
  function highlight(text, hits) {
    var set = new Set(hits || []), out = "";
    for (var i = 0; i < text.length; i++) {
      var c = escapeHtml(text[i]);
      out += set.has(i) ? "<b>" + c + "</b>" : c;
    }
    return out.replace(/<\/b><b>/g, "");
  }
  var pageIcon = '<svg viewBox="0 0 20 20"><path d="M5.5 2.5h6l3.5 3.5v11a.5.5 0 0 1-.5.5h-9a.5.5 0 0 1-.5-.5v-14a.5.5 0 0 1 .5-.5Z"/><path d="M11.5 2.5V6H15M7.5 10h5M7.5 13h5"/></svg>';
  var hashIcon = '<svg viewBox="0 0 20 20"><path d="M8 3.5 6.5 16.5M13.5 3.5 12 16.5M4 7.5h12.5M3.5 12.5H16"/></svg>';

  function render(query) {
    query = query.trim().toLowerCase();
    if (!index) return;
    if (!query) {
      results = featured.map(function (u) { return { e: index.find(function (x) { return x.u === u; }), hits: [] }; })
        .filter(function (r) { return r.e; });
    } else {
      results = [];
      index.forEach(function (e) {
        var r = score(e, query);
        if (r) results.push({ e: e, s: r.s, hits: r.hits, snippet: r.snippet });
      });
      results.sort(function (a, b) { return b.s - a.s; });
      results = results.slice(0, 14);
    }
    picked = 0;
    if (!results.length) {
      list.innerHTML = '<li class="empty">Nothing found for “' + escapeHtml(query) + '”.</li>';
      input.removeAttribute("aria-activedescendant");
      return;
    }
    list.innerHTML = results.map(function (r, i) {
      return '<li role="option" id="sr-' + i + '" aria-selected="' + (i === 0) + '"><a href="' + siteRoot + r.e.u + '" tabindex="-1">' +
        '<span class="ico" aria-hidden="true">' + (r.e.h ? hashIcon : pageIcon) + "</span>" +
        '<span class="t">' + highlight(r.e.t, r.hits) + "</span>" +
        '<span class="s">' + escapeHtml(r.e.s) + "</span>" +
        (r.snippet ? '<span class="x">' + r.snippet + "</span>" : "") + "</a></li>";
    }).join("");
    input.setAttribute("aria-activedescendant", "sr-0");
  }
  function pick(n) {
    var items = list.querySelectorAll('[role="option"]');
    if (!items.length) return;
    picked = (n + items.length) % items.length;
    items.forEach(function (li, i) { li.setAttribute("aria-selected", String(i === picked)); });
    items[picked].scrollIntoView({ block: "nearest" });
    input.setAttribute("aria-activedescendant", "sr-" + picked);
  }
  function openSearch() {
    if (!dialog || dialog.open) return;
    setMenu(false);
    dialog.showModal();
    input.value = "";
    load().then(function () { render(""); }).catch(function () {
      list.innerHTML = '<li class="empty">Search needs the site to be served, not opened as a file.</li>';
    });
  }
  if (dialog) {
    document.querySelectorAll("[data-search-open]").forEach(function (b) { b.addEventListener("click", openSearch); });
    document.addEventListener("keydown", function (event) {
      var typing = /INPUT|TEXTAREA|SELECT/.test(document.activeElement.tagName) || document.activeElement.isContentEditable;
      if ((event.key === "k" || event.key === "K") && (event.metaKey || event.ctrlKey)) { event.preventDefault(); openSearch(); }
      else if (event.key === "/" && !typing && !dialog.open) { event.preventDefault(); openSearch(); }
    });
    input.addEventListener("input", function () { render(input.value); });
    input.addEventListener("keydown", function (event) {
      if (event.key === "ArrowDown") { event.preventDefault(); pick(picked + 1); }
      else if (event.key === "ArrowUp") { event.preventDefault(); pick(picked - 1); }
      else if (event.key === "Enter") {
        var link = list.querySelectorAll('[role="option"] a')[picked];
        if (link) { event.preventDefault(); dialog.close(); location.href = link.href; }
      }
    });
    list.addEventListener("mousemove", function (event) {
      var li = event.target.closest('[role="option"]');
      if (li) pick(Array.prototype.indexOf.call(list.children, li));
    });
    list.addEventListener("click", function (event) { if (event.target.closest("a")) dialog.close(); });
    dialog.addEventListener("click", function (event) { if (event.target === dialog) dialog.close(); });
  }
})();
