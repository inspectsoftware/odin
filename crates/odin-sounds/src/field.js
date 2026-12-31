(() => {
  let e = document.activeElement;
  while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement;
  if (e?.tagName === 'INPUT') return e.type === 'password' ? 'secret' : /^(button|checkbox|radio|range|color|file|image|submit|reset)$/.test(e.type) ? '' : 'text';
  return e?.tagName === 'TEXTAREA' || e?.isContentEditable || document.designMode === 'on' ? 'text' : '';
})()
