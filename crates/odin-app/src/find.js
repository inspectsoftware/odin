(() => {
  const INLINE = /^(a|abbr|acronym|b|bdi|bdo|big|cite|code|data|del|dfn|em|font|i|ins|kbd|label|mark|nobr|q|rp|rt|ruby|s|samp|small|span|strike|strong|sub|sup|time|tt|u|var|wbr)$/;
  const SKIPPED = /^(script|style|noscript|template|textarea|select|iframe|canvas|video|audio|object)$/;
  const MOST = 5000;
  const PAINTED = 300;
  let shown = [];
  let marked = null;
  let layer = null;
  let timer = 0;

  const pattern = (text, exact) => {
    const words = text.split(/\s+/).map((word) => word.replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&'));
    return new RegExp(words.join('\\s+'), exact ? 'gu' : 'giu');
  };

  const collect = (wanted) => {
    const found = [];
    const known = new Map();
    const seen = (box) => {
      if (!box) return false;
      if (!known.has(box)) {
        const style = getComputedStyle(box);
        known.set(box, style.display === 'contents' ? seen(box.parentElement) : style.visibility === 'visible' && box.getClientRects().length > 0);
      }
      return known.get(box);
    };
    let parts = [];
    let text = '';
    const finish = () => {
      let part = 0;
      for (const match of text.matchAll(wanted)) {
        if (found.length === MOST) break;
        const end = match.index + match[0].length;
        while (parts[part + 1]?.from <= match.index) part += 1;
        let last = part;
        while (parts[last + 1]?.from < end) last += 1;
        const pieces = parts.slice(part, last + 1).map(({ node, from }) => ({
          node,
          start: Math.max(0, match.index - from),
          end: Math.min(node.data.length, end - from),
        }));
        if (pieces.some(({ node }) => seen(node.parentElement))) found.push({ pieces });
      }
      parts = [];
      text = '';
    };
    const read = (parent) => {
      for (let node = parent.firstChild; node && found.length < MOST; node = node.nextSibling) {
        if (node.nodeType === Node.TEXT_NODE) {
          if (!node.data) continue;
          parts.push({ node, from: text.length });
          text += node.data;
        } else if (node.nodeType === Node.ELEMENT_NODE && !SKIPPED.test(node.localName)) {
          const inline = INLINE.test(node.localName);
          if (!inline) finish();
          read(node);
          if (!inline) finish();
        }
      }
    };
    read(document.body ?? document.documentElement);
    finish();
    return found;
  };

  const corner = (node) => {
    const box = node.parentElement;
    const area = box.getClientRects()[0] ?? box.getBoundingClientRect();
    const rolls = box !== document.body && box !== document.documentElement;
    return { left: area.left - (rolls ? box.scrollLeft : 0), top: area.top - (rolls ? box.scrollTop : 0) };
  };

  // The engine measures whole boxes only, so each match gets a box of its own for a moment.
  const measure = (places) => {
    const cuts = new Map();
    for (const place of places) {
      if (place.areas) continue;
      place.areas = [];
      for (const piece of place.pieces) {
        if (!piece.node.parentElement || piece.end <= piece.start) continue;
        if (!cuts.has(piece.node)) cuts.set(piece.node, []);
        cuts.get(piece.node).push({ place, piece });
      }
    }
    if (!cuts.size) return;
    const make = () => {
      const made = document.createElementNS('http://www.w3.org/1999/xhtml', 'odin-mark');
      made.style.setProperty('all', 'unset', 'important');
      return made;
    };
    const chosen = getSelection();
    const ends = chosen?.rangeCount ? [chosen.anchorNode, chosen.anchorOffset, chosen.focusNode, chosen.focusOffset] : null;
    const boxes = [];
    try {
      for (const [node, list] of cuts) {
        const whole = make();
        let from = 0;
        for (const { place, piece } of list) {
          const box = make();
          box.textContent = node.data.slice(piece.start, piece.end);
          whole.append(node.data.slice(from, piece.start), box);
          boxes.push({ node, whole, box, place });
          from = piece.end;
        }
        whole.append(node.data.slice(from));
        node.replaceWith(whole);
        list.whole = whole;
      }
      const corners = new Map();
      for (const { whole, box, place } of boxes) {
        if (!corners.has(whole)) corners.set(whole, corner(whole));
        const at = corners.get(whole);
        for (const area of box.getClientRects()) {
          if (area.width && area.height) place.areas.push({ box: whole.parentElement, left: area.left - at.left, top: area.top - at.top, width: area.width, height: area.height });
        }
      }
    } finally {
      for (const [node, list] of cuts) list.whole?.replaceWith(node);
      if (ends && (chosen.anchorNode !== ends[0] || chosen.anchorOffset !== ends[1] || chosen.focusNode !== ends[2] || chosen.focusOffset !== ends[3])) {
        try { chosen.setBaseAndExtent(...ends); } catch {}
      }
    }
  };

  const areas = (place, corners = new Map()) => {
    measure([place]);
    const own = place.areas.length ? null : place.pieces[0].node.parentElement?.getBoundingClientRect();
    if (own) return [own];
    return place.areas.map(({ box, left, top, width, height }) => {
      if (!corners.has(box)) corners.set(box, corner({ parentElement: box }));
      const at = corners.get(box);
      return { left: at.left + left, top: at.top + top, right: at.left + left + width, bottom: at.top + top + height };
    });
  };

  const area = (place) => areas(place)[0] ?? place.pieces[0].node.parentElement?.getBoundingClientRect() ?? { left: 0, top: 0, right: 0, bottom: 0 };

  const overlap = (one, other) => ({
    left: Math.max(one.left, other.left),
    top: Math.max(one.top, other.top),
    right: Math.min(one.right, other.right),
    bottom: Math.min(one.bottom, other.bottom),
  });

  const room = (box, known) => {
    if (!box || box === document.body || box === document.documentElement) return { left: -Infinity, top: -Infinity, right: Infinity, bottom: Infinity };
    if (!known.has(box)) {
      const outside = room(box.parentElement, known);
      const style = getComputedStyle(box);
      const cuts = style.display !== 'inline' && (style.overflowX !== 'visible' || style.overflowY !== 'visible');
      known.set(box, cuts ? overlap(outside, box.getBoundingClientRect()) : outside);
    }
    return known.get(box);
  };

  const paint = () => {
    layer?.remove();
    layer = document.createElementNS('http://www.w3.org/1999/xhtml', 'div');
    layer.style.cssText = 'all:initial;position:absolute;left:0;top:0;width:0;height:0;z-index:2147483647;pointer-events:none';
    document.documentElement.append(layer);
    const origin = layer.getBoundingClientRect();
    const known = new Map();
    const marks = [];
    const corners = new Map();
    measure(shown);
    for (const place of shown) {
      const color = place === marked ? 'rgba(232,140,40,.55)' : 'rgba(255,214,90,.4)';
      const space = room(place.pieces[0].node.parentElement, known);
      for (const rect of areas(place, corners)) {
        const area = overlap(rect, space);
        if (area.right <= area.left || area.bottom <= area.top) continue;
        const mark = document.createElementNS('http://www.w3.org/1999/xhtml', 'div');
        mark.style.cssText = `position:absolute;background:${color};left:${area.left - origin.left}px;top:${area.top - origin.top}px;width:${area.right - area.left}px;height:${area.bottom - area.top}px`;
        marks.push(mark);
      }
    }
    layer.append(...marks);
  };

  const moved = (event) => {
    clearTimeout(timer);
    if (event.type === 'resize') for (const place of shown) place.areas = null;
    timer = setTimeout(paint, event.target === document ? 150 : 0);
  };

  const rest = () => {
    clearTimeout(timer);
    removeEventListener('scroll', moved, true);
    removeEventListener('resize', moved);
    layer?.remove();
    layer = null;
    shown = [];
  };

  const clear = () => {
    rest();
    marked = null;
  };

  const reveal = (place) => {
    for (let box = place.pieces[0].node.parentElement; box && box !== document.body && box !== document.documentElement; box = box.parentElement) {
      if (box.scrollHeight <= box.clientHeight && box.scrollWidth <= box.clientWidth) continue;
      const style = getComputedStyle(box);
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
      const at = area(place);
      const own = box.getBoundingClientRect();
      if (at.top < own.top || at.bottom > own.bottom) box.scrollTop += at.top - (own.top + own.bottom) / 2;
      if (at.left < own.left || at.right > own.right) box.scrollLeft += at.left - (own.left + own.right) / 2;
    }
    const at = area(place);
    const edge = innerHeight / 10;
    const top = at.top < edge || at.bottom > innerHeight - edge ? at.top - innerHeight / 2 : 0;
    const left = at.left < 0 || at.right > innerWidth ? at.left - innerWidth / 2 : 0;
    if (top || left) scrollBy({ left, top, behavior: 'instant' });
  };

  const side = (place) => {
    const [one, other] = [place.pieces[0], marked.pieces[0]];
    if (one.node === other.node) return one.start - other.start;
    return one.node.compareDocumentPosition(other.node) & Node.DOCUMENT_POSITION_PRECEDING ? 1 : -1;
  };

  const first = (places) => {
    const near = places.findIndex((place) => place.pieces[0].node.parentElement.getBoundingClientRect().bottom > 0);
    if (near < 0) return 0;
    const box = places[near].pieces[0].node.parentElement;
    const beside = places.slice(near).filter((place) => place.pieces[0].node.parentElement === box);
    measure(beside);
    return places.indexOf(beside.find((place) => area(place).bottom > 0) ?? places[near]);
  };

  const choose = (places, forward, again) => {
    if (!marked?.pieces[0].node.isConnected) return first(places);
    if (!again) return Math.max(0, places.findIndex((place) => side(place) >= 0));
    if (forward) return Math.max(0, places.findIndex((place) => side(place) > 0));
    const before = places.findLastIndex((place) => side(place) < 0);
    return before < 0 ? places.length - 1 : before;
  };

  const look = (text, forward, again, exact) => {
    if (!text.trim()) {
      clear();
      return '0 0';
    }
    const places = collect(pattern(text, exact));
    if (!places.length) {
      rest();
      return '0 0';
    }
    const at = choose(places, forward, again);
    marked = places[at];
    const from = Math.max(0, Math.min(at - PAINTED / 2, places.length - PAINTED));
    shown = places.slice(from, from + PAINTED);
    reveal(marked);
    paint();
    addEventListener('scroll', moved, true);
    addEventListener('resize', moved);
    return `${at + 1} ${places.length}`;
  };

  return { look, clear };
})()
