(() => {
  const CSS = `
  html[data-odin-pop] { overflow: hidden !important; background: var(--odin-pop-back, #000) !important; }
  [data-odin-pop=path] {
    display: block !important; visibility: hidden !important; opacity: 1 !important; transform: none !important; translate: none !important;
    rotate: none !important; scale: none !important; perspective: none !important; filter: none !important; backdrop-filter: none !important;
    contain: none !important; container-type: normal !important; content-visibility: visible !important; will-change: auto !important;
    clip-path: none !important; clip: auto !important; mask: none !important; mix-blend-mode: normal !important; transition: none !important;
  }
  [data-odin-pop=path] > :not([data-odin-pop]), [data-odin-pop=path] > :not([data-odin-pop]) *,
  [data-odin-pop=off], [data-odin-pop=off] * { visibility: hidden !important; }
  [data-odin-pop=piece] { position: fixed !important; inset: 0 !important; width: 100% !important; height: 100% !important; box-sizing: border-box !important; min-width: 0 !important; min-height: 0 !important; max-width: none !important; max-height: none !important; margin: 0 !important; transform: none !important; translate: none !important; rotate: none !important; scale: none !important; float: none !important; z-index: 2147483647 !important; visibility: visible !important; opacity: 1 !important; border-radius: 0 !important; clip-path: none !important; transition: none !important; pointer-events: auto !important; overflow: auto !important; }
  video[data-odin-pop=piece], iframe[data-odin-pop=piece], canvas[data-odin-pop=piece], img[data-odin-pop=piece] {
    display: block !important; padding: 0 !important; border: 0 !important; object-fit: contain !important; background: #000 !important;
  }`;
  const MARK = 'data-odin-pop';
  let piece = null;
  let marked = [];
  let scrolled = [];
  let observer = null;
  let wake = null;
  let lost = false;
  let undress = [];
  let stopPicking = null;
  let picked = null;

  const parentOf = (node) => node.assignedSlot ?? node.parentElement ?? (node.getRootNode() instanceof ShadowRoot ? node.getRootNode().host : null);
  const ratio = () => (piece instanceof HTMLVideoElement ? piece.videoWidth / piece.videoHeight || 0 : 0);
  function videos(root = document) {
    const found = [...root.querySelectorAll('video')];
    for (const node of root.querySelectorAll('*')) if (node.shadowRoot) found.push(...videos(node.shadowRoot));
    return found;
  }
  function find(source) {
    const rate = (v) => {
      const box = v.getBoundingClientRect();
      return { v, match: Boolean(source) && v.currentSrc === source, playing: !v.paused && !v.ended, area: box.width * box.height };
    };
    const [best] = videos().map(rate).filter((r) => r.area > 0 || r.match)
      .sort((a, b) => b.match - a.match || b.playing - a.playing || b.area - a.area);
    if (!best) return null;
    piece = best.v;
    return best;
  }

  function path() {
    const steps = [];
    for (let node = piece; node && node !== document.documentElement; node = node.parentNode) {
      if (!node.parentElement) return '';
      steps.unshift(`:nth-child(${[...node.parentElement.children].indexOf(node) + 1})`);
    }
    return [':root', ...steps].join(' > ');
  }

  function take(path) {
    if (observer) return true;
    piece = path ? document.querySelector(path) : null;
    if (piece) isolate();
    return Boolean(piece);
  }

  function frame() {
    const area = (node) => node.offsetWidth * node.offsetHeight;
    const [best] = [...document.querySelectorAll('iframe')]
      .filter((node) => (node.allowFullscreen || /fullscreen|picture-in-picture|encrypted-media/.test(node.allow)) && node.offsetWidth >= 200 && node.offsetHeight >= 110)
      .sort((a, b) => area(b) - area(a));
    piece = best ?? null;
    return piece;
  }

  function video(alone, source = '', frames = false) {
    if (observer) return measure();
    if (!find(source) && !(frames && frame())) return null;
    const size = { ...measure(), path: path() };
    if (alone) isolate();
    return size;
  }

  function measure() {
    const box = piece.getBoundingClientRect();
    return { video: piece instanceof HTMLVideoElement, ratio: ratio(), width: box.width, height: box.height };
  }

  function mark(node, value) {
    node.setAttribute(MARK, value);
    marked.push(node);
  }
  function unmark() {
    for (const node of marked) node.removeAttribute(MARK);
    marked = [];
  }
  function markAll() {
    unmark();
    mark(piece, 'piece');
    for (let node = piece, up = parentOf(piece); up; node = up, up = parentOf(up)) {
      mark(up, 'path');
      const root = node.parentNode;
      if (root instanceof ShadowRoot) for (const other of root.children) if (other !== node && !other.hasAttribute(MARK)) mark(other, 'off');
    }
  }
  const isWhole = () => {
    for (let node = piece; node; node = parentOf(node)) {
      if (!node.hasAttribute(MARK)) return false;
      if (node === document.documentElement) return true;
    }
    return false;
  };
  function backdrop() {
    if (/^(VIDEO|IFRAME|CANVAS|IMG)$/.test(piece.tagName)) return '#000';
    for (let node = piece; node; node = parentOf(node)) {
      const color = getComputedStyle(node).backgroundColor;
      if (!/^rgba\(.*, 0\)$|^transparent$/.test(color)) return color;
    }
    return getComputedStyle(document.documentElement).colorScheme.includes('dark') ? '#121212' : '#fff';
  }
  function dress(root, text) {
    if (root.adoptedStyleSheets) {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(text);
      root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
      undress.push(() => { root.adoptedStyleSheets = [...root.adoptedStyleSheets].filter((other) => other !== sheet); });
    } else {
      const style = document.createElement('style');
      style.textContent = text;
      (root.head ?? root).append(style);
      undress.push(() => style.remove());
    }
  }
  function isolate() {
    if (observer) return;
    const style = getComputedStyle(piece);
    const display = /^(inline|contents|none)$/.test(style.display) ? 'block' : style.display;
    const own = `html[${MARK}] { --odin-pop-back: ${backdrop()}; } :not(video, iframe, canvas, img)[${MARK}=piece] { display: ${display} !important; }`;
    scrolled = [...document.querySelectorAll('*')].filter((n) => n.scrollTop || n.scrollLeft).map((n) => [n, n.scrollLeft, n.scrollTop]);
    for (const root of new Set([document, piece.getRootNode()])) dress(root, CSS + own);
    lost = false;
    markAll();
    let waiting = 0;
    observer = new MutationObserver(() => {
      if (waiting || isWhole()) return;
      waiting = setTimeout(() => {
        waiting = 0;
        if (!observer || isWhole()) return;
        const wasVideo = piece instanceof HTMLVideoElement;
        if (piece.isConnected || (wasVideo && find(''))) {
          lost = false;
          markAll();
          listen();
          tell();
        } else {
          lost = true;
          tell();
        }
      }, 100);
    });
    observer.observe(document, { childList: true, subtree: true });
    listen();
  }

  const EVENTS = ['play', 'pause', 'ended', 'resize', 'loadedmetadata'];
  const tell = () => wake?.(status());
  let heard = null;
  function listen() {
    if (heard === piece) return;
    for (const name of EVENTS) heard?.removeEventListener(name, tell);
    heard = piece instanceof HTMLVideoElement ? piece : null;
    for (const name of EVENTS) heard?.addEventListener(name, tell);
  }
  const status = () => ({ lost, paused: heard ? heard.paused : true, ratio: ratio() });
  const watch = (known) => new Promise((resolve) => {
    wake = (value) => {
      if (JSON.stringify(value) === JSON.stringify(known)) return;
      wake = null;
      resolve(value);
    };
    tell();
  });

  function release() {
    if (!observer) return;
    observer.disconnect();
    observer = null;
    for (const name of EVENTS) heard?.removeEventListener(name, tell);
    heard = null;
    unmark();
    lost = true;
    tell();
    for (const off of undress) off();
    undress = [];
    const back = () => { for (const [node, left, top] of scrolled) node.scrollTo({ left, top, behavior: 'instant' }); };
    back();
    const again = () => { back(); scrolled = []; };
    addEventListener('resize', () => requestAnimationFrame(again), { once: true });
  }

  function control(action, amount) {
    if (!(piece instanceof HTMLVideoElement)) return;
    if (action === 'play') piece.paused ? piece.play().catch(() => {}) : piece.pause();
    if (action === 'pause') piece.pause();
    if (action === 'seek' && Number.isFinite(piece.duration)) piece.currentTime = Math.min(piece.duration, Math.max(0, piece.currentTime + amount));
  }
  function pick({ hint, accent, back, ink }) {
    stopPicking?.();
    picked = null;
    const host = document.createElement('div');
    const css = (node, text) => { node.style.cssText = text; return node; };
    css(host, 'all: initial; position: fixed; inset: 0; z-index: 2147483647; cursor: crosshair;');
    const root = host.attachShadow({ mode: 'closed' });
    const frame = css(document.createElement('div'), `position: fixed; display: none; box-sizing: border-box; border: 2px solid ${accent}; border-radius: 4px; box-shadow: 0 0 0 100vmax rgb(0 0 0 / .38); pointer-events: none;`);
    const note = css(document.createElement('div'), `position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); max-width: calc(100% - 32px); padding: 9px 15px; border-radius: 9px; background: ${back}; color: ${ink}; font: 13px/1.45 "Segoe UI Variable Text", "Segoe UI", sans-serif; box-shadow: 0 0 0 1px rgb(128 128 128 / .35), 0 8px 24px rgb(0 0 0 / .4); pointer-events: none;`);
    note.textContent = hint;
    root.append(frame, note);
    document.documentElement.append(host);

    let chosen = null;
    let smaller = [];
    const show = (node) => {
      chosen = node;
      const box = node.getBoundingClientRect();
      Object.assign(frame.style, { display: 'block', left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px` });
    };
    const under = (x, y) => {
      let node = document.elementsFromPoint(x, y).find((n) => n !== host);
      while (node?.shadowRoot) {
        const inner = node.shadowRoot.elementsFromPoint(x, y).find((n) => n.getRootNode() === node.shadowRoot);
        if (!inner) break;
        node = inner;
      }
      while (node && (node.offsetWidth < 48 || node.offsetHeight < 24) && parentOf(node)) node = parentOf(node);
      return node && node !== document.documentElement ? node : document.body;
    };
    return new Promise((resolve) => {
      const own = (e) => { e.preventDefault(); e.stopImmediatePropagation(); };
      const move = (e) => {
        own(e);
        const node = under(e.clientX, e.clientY);
        if (e.movementX || e.movementY || !chosen) { smaller = []; show(node); }
      };
      const key = (e) => {
        if (!['Escape', 'Enter', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
        own(e);
        if (e.key === 'Escape') finish(false);
        else if (e.key === 'Enter' && chosen) finish(true);
        else if (e.key === 'ArrowUp' && chosen && chosen !== document.body && parentOf(chosen)) { smaller.push(chosen); show(parentOf(chosen)); }
        else if (e.key === 'ArrowDown' && smaller.length) show(smaller.pop());
      };
      const click = (e) => {
        own(e);
        if (e.button !== 0) return finish(false);
        if (!chosen) show(under(e.clientX, e.clientY));
        return finish(true);
      };
      const redraw = () => chosen && show(chosen);
      const listeners = [['mousemove', move], ['click', click], ['contextmenu', click], ['keydown', key], ['scroll', redraw], ...['pointerdown', 'pointerup', 'mousedown', 'mouseup', 'auxclick', 'dblclick'].map((n) => [n, own])];
      function finish(result) {
        for (const [name, fn] of listeners) removeEventListener(name, fn, true);
        host.remove();
        stopPicking = null;
        if (result) piece = chosen;
        picked = result ? { ...measure(), path: path() } : false;
        resolve(picked);
      }
      stopPicking = () => finish(false);
      for (const [name, fn] of listeners) addEventListener(name, fn, { capture: true, passive: false });
    });
  }

  return { video, take, isolate, watch, release, control, pick, picked: () => picked, cancelPick: () => stopPicking?.() };
})
