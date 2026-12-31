((own) => {
  const MUSIC = /^(music\.youtube\.com|www\.youtube\.com|soundcloud\.com|open\.spotify\.com|music\.apple\.com|www\.deezer\.com|music\.yandex\.(ru|com|kz|by|uz)|([\w-]+\.)?bandcamp\.com|(listen\.)?tidal\.com|vk\.com)$/;
  if (globalThis !== globalThis.top || 'odinPlayer' in globalThis || !(own || MUSIC.test(location.hostname))) return;
  const handlers = new Map();
  let played = [];
  let told = null;

  const watch = (owner, name, seen) => {
    if (typeof owner?.prototype?.[name] !== 'function') return;
    owner.prototype[name] = new Proxy(owner.prototype[name], {
      apply(target, self, args) {
        const result = Reflect.apply(target, self, args);
        seen(self, args);
        return result;
      },
    });
  };
  watch(globalThis.MediaSession, 'setActionHandler', (_self, [action, handler]) => {
    if (handler) handlers.set(String(action), handler);
    else handlers.delete(String(action));
  });
  watch(globalThis.HTMLMediaElement, 'play', (self) => {
    played = [new WeakRef(self), ...played.filter((ref) => ref.deref() && ref.deref() !== self)].slice(0, 6);
    told?.(self);
  });

  Object.defineProperty(globalThis, 'odinPlayer', {
    value: Object.freeze({
      elements: () => played.map((ref) => ref.deref()).filter(Boolean),
      listen: (job) => { told = job; },
      actions: () => [...handlers.keys()],
      act: (action, seekTime) => { handlers.get(action)(seekTime === undefined ? { action } : { action, seekTime }); },
    }),
  });
})
