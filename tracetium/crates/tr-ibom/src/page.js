'use strict';
(() => {
  const data = JSON.parse(document.getElementById('data').textContent);
  const el = (tag, props, ...children) => {
    const e = Object.assign(document.createElement(tag), props || {});
    e.append(...children);
    return e;
  };
  const plural = (n, word) => n + ' ' + word + (n === 1 ? '' : 's');

  // ---- state
  let variant = data.first;
  let line = -1; // selected line
  let part = -1; // selected component, -1: all parts of the line
  let side = 'both';
  let query = '';
  let hideDone = false;
  let placed = new Set();
  let stored = true;
  const lines = () => (data.variants[variant] || { lines: [] }).lines;

  // Every part of a variant has a key made of what is mounted there: a part whose value or footprint changed in a
  // newer file has to be placed again. Parts with the same name are counted.
  for (const v of data.variants) {
    const seen = new Map();
    v.parts = [];
    v.lines.forEach((l, li) => {
      l.items = l.parts.map(([name, index]) => {
        const base = JSON.stringify([name, l.value, l.footprint]);
        const n = seen.get(base) || 0;
        seen.set(base, n + 1);
        const item = { name, index, line: li, key: n ? base + n : base };
        if (index !== null) v.parts[index] = item;
        return item;
      });
      l.text = [l.value, l.footprint, ...l.parts.map((p) => p[0]), ...l.params.flatMap(([k, v]) => [k, ...v.map((x) => x[0])])].join('\n').toLowerCase();
    });
  }
  const itemOf = (index) => (data.variants[variant] ? data.variants[variant].parts[index] : undefined);

  // ---- memory of the browser
  const storeKey = () =>
    'tracetium-bom ' + JSON.stringify([data.project, data.board, (data.variants[variant] || {}).name]);
  function load() {
    placed = new Set();
    try {
      const v = JSON.parse(localStorage.getItem(storeKey()) || '[]');
      if (Array.isArray(v)) placed = new Set(v.filter((k) => typeof k === 'string'));
    } catch (e) {
      if (!(e instanceof SyntaxError)) stored = false;
    }
  }
  function save() {
    try {
      localStorage.setItem(storeKey(), JSON.stringify([...placed]));
      stored = true;
    } catch (e) {
      stored = false;
    }
  }
  function setPlaced(items, on) {
    for (const i of items) {
      if (on) placed.add(i.key);
      else placed.delete(i.key);
    }
    save();
    refresh();
  }

  // ---- page
  const title = el('h1', { textContent: data.board + ' – ' + data.project });
  const pick = el('select', { ariaLabel: 'Variant' });
  data.variants.forEach((v, i) => pick.append(el('option', { value: String(i), textContent: v.name })));
  pick.value = String(variant);
  const search = el('input', { type: 'search', placeholder: 'Search the parts', ariaLabel: 'Search the parts' });
  const hide = el('input', { type: 'checkbox' });
  const progress = el('span', { id: 'progress', role: 'status' });
  const note = el('span', { className: 'weak' });
  const clear = el('button', { type: 'button', textContent: 'Clear Ticks' });
  const sideButtons = [['both', 'Both Sides'], ['0', 'Top'], ['1', 'Bottom']].map(([id, text]) => {
    const b = el('button', { type: 'button', textContent: text });
    b.addEventListener('click', () => { side = id; layout(); });
    b.dataset.side = id;
    return b;
  });
  const fit = el('button', { type: 'button', textContent: 'Fit', title: 'Show the whole board' });
  const body = el('tbody');
  const empty = el('div', { className: 'empty', hidden: true });
  const head = el('tr');
  for (const [text, cls] of [['Placed', ''], ['Qty', 'n'], ['Parts', ''], ['Value', ''], ['Footprint', '']]) {
    head.append(el('th', { textContent: text, className: cls, scope: 'col' }));
  }
  const detail = el('section', { id: 'detail', ariaLabel: 'Selected parts' });
  const views = [0, 1].map((s) => {
    const canvas = el('canvas', { role: 'img' });
    const figure = el('figure', {}, canvas,
      el('figcaption', { textContent: s ? 'Bottom side, seen from below' : 'Top side' }));
    canvas.ariaLabel = s ? 'Bottom side of the board' : 'Top side of the board';
    return { side: s, canvas, figure, scale: 1, x: 0, y: 0 };
  });
  document.body.prepend(
    el('header', {}, title, ...(data.variants.length > 1 ? [el('label', {}, 'Variant ', pick)] : []), search,
      el('label', {}, hide, ' Hide placed'), progress, clear, el('div', {}, ...sideButtons, fit), note),
    el('main', {},
      el('div', { id: 'list' },
        el('div', { id: 'rows' }, el('table', {}, el('thead', {}, head), body), empty), detail),
      el('div', { id: 'views' }, ...views.map((v) => v.figure))));

  // ---- table
  let rows = [];
  function buildRows() {
    rows = lines().map((l, i) => {
      const tick = el('input', { type: 'checkbox', disabled: !l.fitted });
      tick.ariaLabel = 'Placed: ' + l.items.map((p) => p.name).join(', ');
      tick.addEventListener('click', (e) => e.stopPropagation());
      tick.addEventListener('change', () => setPlaced(l.items, tick.checked));
      const names = l.items.map((p) => p.name).join(', ') + (l.fitted ? '' : ' (not fitted)');
      const row = el('tr', { tabIndex: 0, className: l.fitted ? '' : 'off' }, el('td', {}, tick),
        el('td', { className: 'n', textContent: String(l.items.length) }),
        el('td', { title: names }, el('div', { className: 'parts', textContent: names })),
        ...[l.value, l.footprint].map((t) => el('td', { textContent: t })));
      row.addEventListener('click', () => select(line === i && part < 0 ? -1 : i, -1));
      row.addEventListener('keydown', (e) => {
        if (e.target !== row) return;
        const step = { ArrowDown: 'nextElementSibling', ArrowUp: 'previousElementSibling' }[e.key];
        if (step) {
          let r = row[step];
          while (r && r.hidden) r = r[step];
          if (r) { r.focus(); r.click(); }
        } else if (e.key === 'Enter') row.click();
        else if (e.key === ' ') tick.click();
        else return;
        e.preventDefault();
      });
      return { row, tick };
    });
    body.replaceChildren(...rows.map((r) => r.row));
  }

  const isDone = (l) => l.items.every((p) => placed.has(p.key));

  function refresh() {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    let shown = 0;
    let all = 0;
    let done = 0;
    lines().forEach((l, i) => {
      const { row, tick } = rows[i];
      const n = l.items.filter((p) => placed.has(p.key)).length;
      const full = l.fitted && n === l.items.length;
      if (l.fitted) {
        all += l.items.length;
        done += n;
        tick.checked = full;
        tick.indeterminate = n > 0 && !full;
      }
      row.classList.toggle('done', full);
      row.hidden = !words.every((w) => l.text.includes(w)) || (hideDone && full);
      row.setAttribute('aria-selected', String(i === line));
      if (!row.hidden) shown += 1;
    });
    progress.textContent = done + ' of ' + all + ' placed';
    clear.disabled = done === 0;
    note.textContent = stored ? '' : 'This browser does not keep the ticks after the page is closed.';
    empty.hidden = shown > 0;
    empty.textContent = lines().length ? 'No line fits the search and the filter.' : 'The board has no parts.';
    showDetail();
    draw();
  }

  function showDetail() {
    const l = lines()[line];
    if (!l) {
      const p = data.parts[part];
      detail.replaceChildren(el('p', {
        className: 'weak',
        textContent: p ? p.name + ' is not in the bill of materials.' : 'Click a line or a part on the board.',
      }));
      return;
    }
    const chips = el('div', { className: 'chips' });
    for (const p of l.items) {
      const tick = el('input', { type: 'checkbox', disabled: !l.fitted, checked: l.fitted && placed.has(p.key) });
      tick.addEventListener('change', () => setPlaced([p], tick.checked));
      const where = p.index === null ? ' (not on the board)' : data.parts[p.index].side ? ' (bottom)' : '';
      const name = el(p.index !== null && p.index === part ? 'strong' : 'span', { textContent: p.name });
      chips.append(el('label', {}, tick, ' ', name, el('span', { className: 'weak', textContent: where })));
    }
    detail.replaceChildren(
      el('h2', { textContent: [plural(l.items.length, 'part'), l.value, l.footprint].filter((t) => t.trim()).join(' · ') }),
      ...(l.fitted ? [] : [el('p', { textContent: 'Not fitted in this variant.' })]), chips,
      ...l.params.map(([k, values]) => el('p', {}, el('span', { className: 'weak', textContent: k + ': ' }),
        // parts of one value and footprint may still differ here: which part has which
        values.map(([v, names]) => (names ? (v || '–') + ' (' + names.join(', ') + ')' : v)).join(', '))));
  }

  function select(newLine, newPart) {
    line = newLine;
    part = newPart;
    const marked = selection();
    // the view that shows the parts, and the whole board when a part is outside the picture
    if (marked.length && side !== 'both' && !marked.some((i) => String(data.parts[i].side) === side)) {
      side = String(data.parts[marked[0]].side);
      layout();
    }
    for (const v of views) {
      if (marked.some((i) => data.parts[i].side === v.side && !visible(v, data.parts[i].box))) fitView(v);
    }
    refresh();
    if (part >= 0 && rows[line]) rows[line].row.scrollIntoView({ block: 'nearest' });
  }

  /** Components drawn as selected. */
  function selection() {
    if (part >= 0) return [part];
    const l = lines()[line];
    return l ? l.items.map((p) => p.index).filter((i) => i !== null) : [];
  }

  // ---- board
  const outline = new Path2D(data.outline);
  const holes = new Path2D(data.holes);
  const silk = data.silk.map((runs) => runs.map((r) => ({
    dark: r.dark, fill: new Path2D(r.fill), lines: r.lines.map(([w, d]) => [w, new Path2D(d)]),
  })));
  const shapes = data.parts.map((p) => ({ outline: new Path2D(p.outline), pads: p.pads.map((d) => new Path2D(d)) }));
  const allPads = [0, 1].map((s) => new Path2D(data.free[s] + data.parts.map((p) => p.pads[s]).join('')));
  const size = (() => {
    // the outline, and the parts too: some stand beside the board
    const b = [Infinity, Infinity, -Infinity, -Infinity];
    const add = (x, y) => {
      b[0] = Math.min(b[0], x); b[1] = Math.min(b[1], y);
      b[2] = Math.max(b[2], x); b[3] = Math.max(b[3], y);
    };
    for (const p of data.parts) { add(p.box[0], p.box[1]); add(p.box[2], p.box[3]); }
    if (data.extent) { add(data.extent[0], data.extent[1]); add(data.extent[2], data.extent[3]); }
    return b[0] < b[2] && b[1] < b[3] ? b : [0, 0, 100, 100];
  })();

  // The bottom side is seen from below: X runs to the left.
  const dir = (v) => (v.side ? -1 : 1);
  const toScreen = (v, x, y) => [v.x + dir(v) * v.scale * x, v.y - v.scale * y];
  const toBoard = (v, x, y) => [(x - v.x) / (dir(v) * v.scale), (v.y - y) / v.scale];

  function fitView(v) {
    const w = v.canvas.clientWidth;
    const h = v.canvas.clientHeight;
    if (!w || !h) return;
    const [x0, y0, x1, y1] = size;
    v.scale = 0.92 * Math.min(w / (x1 - x0), h / (y1 - y0));
    v.x = w / 2 - dir(v) * v.scale * (x0 + x1) / 2;
    v.y = h / 2 + v.scale * (y0 + y1) / 2;
    v.fitted = true;
  }
  function visible(v, b) {
    if (!v.canvas.clientWidth) return true;
    const [x, y] = toScreen(v, (b[0] + b[2]) / 2, (b[1] + b[3]) / 2);
    return x >= 0 && y >= 0 && x <= v.canvas.clientWidth && y <= v.canvas.clientHeight;
  }

  let waiting = false;
  function draw() {
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => {
      waiting = false;
      const css = getComputedStyle(document.documentElement);
      const color = (name) => css.getPropertyValue('--' + name).trim();
      const marked = new Set(selection());
      for (const v of views) if (!v.figure.hidden) paint(v, color, marked);
    });
  }

  function paint(v, color, marked) {
    const c = v.canvas.getContext('2d');
    const ratio = window.devicePixelRatio || 1;
    const w = v.canvas.clientWidth;
    const h = v.canvas.clientHeight;
    if (v.canvas.width !== Math.round(w * ratio) || v.canvas.height !== Math.round(h * ratio)) {
      v.canvas.width = Math.round(w * ratio);
      v.canvas.height = Math.round(h * ratio);
    }
    c.setTransform(1, 0, 0, 1, 0, 0);
    c.clearRect(0, 0, v.canvas.width, v.canvas.height);
    const s = v.scale * ratio;
    c.setTransform(dir(v) * s, 0, 0, -s, v.x * ratio, v.y * ratio);
    const px = 1 / v.scale; // one screen pixel in mm
    c.lineCap = c.lineJoin = 'round';
    c.fillStyle = color('board');
    c.fill(outline);
    for (const run of silk[v.side]) {
      c.fillStyle = c.strokeStyle = color(run.dark ? 'silk' : 'board');
      c.fill(run.fill);
      for (const [lw, d] of run.lines) { c.lineWidth = Math.max(lw, 0.6 * px); c.stroke(d); }
    }
    c.fillStyle = color('pad');
    c.fill(allPads[v.side]);
    c.strokeStyle = color('text');
    c.lineWidth = px;
    c.stroke(outline);
    const view = [...toBoard(v, 0, h), ...toBoard(v, w, 0)];
    const [left, right] = [Math.min(view[0], view[2]), Math.max(view[0], view[2])];
    const labels = [];
    data.parts.forEach((p, i) => {
      if (p.box[2] < left || p.box[0] > right || p.box[3] < view[1] || p.box[1] > view[3]) return;
      const item = itemOf(i);
      const off = item && !lines()[item.line].fitted;
      const done = item && !off && placed.has(item.key);
      const on = marked.has(i);
      const here = p.side === v.side;
      if (on) {
        // the pads of a selected part show on both sides, its body only where it stands
        c.fillStyle = color('sel');
        c.fill(shapes[i].pads[v.side]);
        if (here) { c.globalAlpha = 0.45; c.fill(shapes[i].outline); c.globalAlpha = 1; }
      } else if (done && here) {
        c.fillStyle = color('done');
        c.globalAlpha = 0.4;
        c.fill(shapes[i].outline);
        c.globalAlpha = 1;
      }
      if (!here) return;
      c.strokeStyle = color(on ? 'sel' : off ? 'off' : done ? 'done' : 'body');
      c.lineWidth = (on ? 2.5 : off ? 1.6 : 1) * px;
      c.stroke(shapes[i].outline);
      if (off) {
        c.beginPath();
        c.moveTo(p.box[0], p.box[1]); c.lineTo(p.box[2], p.box[3]);
        c.moveTo(p.box[0], p.box[3]); c.lineTo(p.box[2], p.box[1]);
        c.stroke();
      }
      labels.push([p, (done ? '✓ ' : '') + p.name, on]);
    });
    c.fillStyle = color('hole');
    c.fill(holes);
    // names in screen pixels, so that they are never mirrored
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    c.textAlign = 'center';
    c.textBaseline = 'middle';
    for (const [p, text, on] of labels) {
      const wide = (p.box[2] - p.box[0]) * v.scale;
      const high = (p.box[3] - p.box[1]) * v.scale;
      const font = Math.min(16, high * 0.8, (wide * 1.7) / Math.max(text.length, 1));
      if (font < 7 && !(on && marked.size === 1)) continue;
      const [x, y] = toScreen(v, (p.box[0] + p.box[2]) / 2, (p.box[1] + p.box[3]) / 2);
      c.font = '600 ' + Math.max(font, 11 * (on && marked.size === 1)) + 'px system-ui, sans-serif';
      c.lineWidth = 3;
      c.strokeStyle = color('hole');
      c.strokeText(text, x, y);
      c.fillStyle = color('name');
      c.fillText(text, x, y);
    }
  }

  /** The smallest part under a point of the picture; a part of the other side only by its pads. */
  function partAt(v, sx, sy) {
    const [x, y] = toBoard(v, sx, sy);
    const reach = 3 / v.scale;
    const c = v.canvas.getContext('2d');
    c.save();
    c.setTransform(1, 0, 0, 1, 0, 0);
    let best = -1;
    let area = Infinity;
    data.parts.forEach((p, i) => {
      const [x0, y0, x1, y1] = p.box;
      if (x < x0 - reach || x > x1 + reach || y < y0 - reach || y > y1 + reach) return;
      const small = Math.max(x1 - x0, y1 - y0) * v.scale < 8; // smaller than a finger: its box is enough
      const hit = c.isPointInPath(shapes[i].pads[v.side], x, y) ||
        (p.side === v.side && (small || c.isPointInPath(shapes[i].outline, x, y)));
      const a = (x1 - x0) * (y1 - y0);
      if (hit && a < area) { best = i; area = a; }
    });
    c.restore();
    return best;
  }

  function zoom(v, x, y, factor) {
    const [bx, by] = toBoard(v, x, y);
    v.scale = Math.min(4000, Math.max(0.05, v.scale * factor));
    v.x = x - dir(v) * v.scale * bx;
    v.y = y + v.scale * by;
    v.fitted = false;
    draw();
  }

  for (const v of views) {
    const pointers = new Map();
    let moved = 0;
    const at = (e) => [e.offsetX, e.offsetY];
    v.canvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      const step = e.deltaMode === 1 ? e.deltaY * 30 : e.deltaY;
      zoom(v, ...at(e), Math.exp(-Math.max(-300, Math.min(300, step)) / 500));
    }, { passive: false });
    v.canvas.addEventListener('pointerdown', (e) => {
      if (!pointers.size) moved = 0;
      pointers.set(e.pointerId, at(e));
      v.canvas.setPointerCapture(e.pointerId);
    });
    v.canvas.addEventListener('pointermove', (e) => {
      const old = pointers.get(e.pointerId);
      if (!old) return;
      const now = at(e);
      const other = [...pointers].find(([id]) => id !== e.pointerId);
      pointers.set(e.pointerId, now);
      moved += Math.hypot(now[0] - old[0], now[1] - old[1]);
      if (other) {
        const d = (p) => Math.hypot(p[0] - other[1][0], p[1] - other[1][1]);
        if (d(old) > 0) zoom(v, ...other[1], d(now) / d(old));
      } else if (moved > 4) {
        v.x += now[0] - old[0];
        v.y += now[1] - old[1];
        v.fitted = false;
        draw();
      }
    });
    const end = (e, click) => {
      if (!pointers.delete(e.pointerId) || pointers.size || !click || moved > 4) return;
      const i = partAt(v, ...at(e));
      const item = itemOf(i);
      select(item ? item.line : -1, i);
    };
    v.canvas.addEventListener('pointerup', (e) => end(e, true));
    v.canvas.addEventListener('pointercancel', (e) => end(e, false));
  }

  function layout() {
    for (const b of sideButtons) b.setAttribute('aria-pressed', String(b.dataset.side === side));
    for (const v of views) {
      v.figure.hidden = side !== 'both' && side !== String(v.side);
      if (!v.figure.hidden && v.fitted !== false) fitView(v);
    }
    draw();
  }

  pick.addEventListener('change', () => {
    variant = Number(pick.value);
    line = part = -1;
    load();
    buildRows();
    refresh();
  });
  search.addEventListener('input', () => { query = search.value; refresh(); });
  hide.addEventListener('change', () => { hideDone = hide.checked; refresh(); });
  fit.addEventListener('click', () => { views.forEach(fitView); draw(); });
  clear.addEventListener('click', () => {
    if (window.confirm('Clear all ticks of this variant?')) setPlaced(lines().flatMap((l) => l.items), false);
  });
  new ResizeObserver(layout).observe(document.getElementById('views'));
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', draw);
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && document.activeElement !== search) select(-1, -1);
  });

  detail.after(el('p', { id: 'made', textContent: 'Made by ' + data.program }));
  load();
  buildRows();
  layout();
  refresh();
})();
