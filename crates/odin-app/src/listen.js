((known) => {
  const KEY = Symbol.for('odin.heard');
  const NAMES = ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied'];
  globalThis[KEY]?.();
  return new Promise((resolve) => {
    const hook = globalThis.odinPlayer;
    const media = () => [...(hook?.elements?.() ?? []), ...document.querySelectorAll('audio, video')];
    const on = (e) => !e.paused && !e.ended;
    const state = () => {
      const playing = media().filter(on);
      if (playing.some((e) => !e.muted && e.volume > 0)) return 'sound';
      return playing.length ? 'silent' : 'quiet';
    };
    const heard = new Set();
    const attach = (node) => {
      heard.add(node);
      for (const name of NAMES) node.addEventListener(name, tell, true);
    };
    const finish = (value) => {
      for (const node of heard) for (const name of NAMES) node.removeEventListener(name, tell, true);
      hook?.listen?.(null);
      delete globalThis[KEY];
      resolve(value);
    };
    const look = () => {
      const now = state();
      if (now !== known) finish(now);
    };
    function tell(event) {
      attach(event.target);
      look();
    }
    Object.defineProperty(globalThis, KEY, { value: () => finish(null), configurable: true });
    hook?.listen?.((element) => {
      attach(element);
      look();
    });
    [document, ...media().filter(on)].forEach(attach);
    look();
  });
})
