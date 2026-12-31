(() => {
  const KEY = 'yt-player-quality';
  const MARK = Symbol.for('odin.quality');
  const LEVELS = ['tiny', 'small', 'medium', 'large', 'hd720', 'hd1080', 'hd1440', 'hd2160', 'hd2880', 'highres'];
  const level = (name) => LEVELS.indexOf(name);
  if (window[MARK]) return 'low';
  const store = localStorage;
  if (document.pictureInPictureElement || window.documentPictureInPicture?.window) return 'later';
  const players = [...document.querySelectorAll('#movie_player, #shorts-player')].filter((p) => p.setPlaybackQualityRange && p.getPlaybackQuality);
  const playing = players.filter((p) => p.querySelector('video')?.paused === false);
  if (!playing.length) return '';
  const most = playing.every((p) => ['tiny', 'small', 'medium'].includes(p.getPlaybackQuality())) ? 360 : 480;

  const real = Storage.prototype.getItem;
  const stored = () => Reflect.apply(real, store, [KEY]);
  function getItem(key) {
    if (window[MARK] !== getItem || key !== KEY || this !== store) return Reflect.apply(real, this, arguments);
    let wish = 0;
    try { wish = JSON.parse(JSON.parse(stored()).data).quality; } catch { }
    const now = Date.now();
    return JSON.stringify({ data: JSON.stringify({ quality: Math.min(Number(wish) || most, most), previousQuality: 1080 }), expiration: now + 86_400_000, creation: now - 5000 });
  }
  const tell = (player, from, to) => {
    const before = stored();
    try {
      player.setPlaybackQualityRange(from, to);
    } finally {
      if (stored() !== before) {
        if (before === null) store.removeItem(KEY);
        else store.setItem(KEY, before);
      }
    }
  };
  const picked = new Map();
  getItem.undo = () => {
    delete window[MARK];
    if (Storage.prototype.getItem === getItem) Storage.prototype.getItem = real;
    for (const [player, quality] of picked) {
      try {
        if (player.getPreferredQuality() !== 'auto') continue;
        const levels = (player.getAvailableQualityLevels?.() ?? []).filter((x) => level(x) >= 0 && level(x) <= level(quality)).sort((x, y) => level(y) - level(x));
        tell(player, levels.find((x) => x !== quality) ?? 'tiny', quality);
      } catch { }
    }
  };
  Object.defineProperty(window, MARK, { value: getItem, configurable: true });
  Storage.prototype.getItem = getItem;

  try {
    for (const player of players) {
      const quality = player.getPreferredQuality?.();
      if (!(level(quality) > level('large'))) continue;
      picked.set(player, quality);
      tell(player, 'auto', 'auto');
    }
  } catch {
    getItem.undo();
    return '';
  }
  return 'low';
})()
