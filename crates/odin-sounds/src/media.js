((command, value) => {
  const hook = typeof globalThis.odinPlayer?.elements === 'function' ? globalThis.odinPlayer : null;
  const on = (e) => !e.paused && !e.ended;
  const rank = (e) => (on(e) ? 4 : 0) + (e.muted || !e.volume ? 0 : 2) + (e.currentTime > 0 ? 1 : 0);
  const el = [...new Set([...(hook?.elements() ?? []), ...document.querySelectorAll('audio, video')])]
    .sort((a, b) => rank(b) - rank(a) || (b.duration || 0) - (a.duration || 0))[0];
  const session = navigator.mediaSession;
  const data = session?.metadata?.title ? session.metadata : null;
  if (!data && (!el || el.duration < 5)) return null;

  const can = hook?.actions() ?? [];
  const act = (action, time) => {
    if (!can.includes(action)) return false;
    try { hook.act(action, time); } catch { return false; }
    return true;
  };
  const playing = () => (el ? on(el) : session.playbackState === 'playing');
  if (command === 'toggle') {
    if (playing()) act('pause') || el?.pause();
    else act('play') || el?.play().catch(() => {});
  }
  if (command === 'nexttrack') act('nexttrack');
  if (command === 'previoustrack' && !act('previoustrack') && el) el.currentTime = 0;
  if (command === 'seek' && el && !act('seekto', value)) el.currentTime = value;
  if (command === 'volume' && el) { el.volume = value; el.muted = false; }

  const cut = (text, max) => (typeof text === 'string' ? text.slice(0, max) : undefined);
  const covers = [...(data?.artwork ?? [])].map(({ src, sizes }) => ({ src, width: parseInt(sizes, 10) || 0 })).sort((a, b) => a.width - b.width);
  const art = (covers.find((c) => c.width >= 250) ?? covers.at(-1))?.src;
  return {
    title: cut(data?.title, 400), artist: cut(data?.artist, 400), art: art?.length < 1000000 ? art : undefined,
    playing: playing(), time: el?.currentTime, duration: el?.duration, volume: el ? (el.muted ? 0 : el.volume) : null,
    next: can.includes('nexttrack'), previous: can.includes('previoustrack') || Boolean(el), toggle: Boolean(el) || can.includes('play'),
  };
})
