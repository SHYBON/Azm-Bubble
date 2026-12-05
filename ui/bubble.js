(() => {
  // الهاتف نافذة واحدة فقط: الفقاعة تصير اللوحة على كامل الشاشة.
  if (/android|iphone|ipad|mobile/i.test(navigator.userAgent)) {
    location.replace('panel.html');
    return;
  }

  const core = window.__TAURI__ && window.__TAURI__.core;
  const evt = window.__TAURI__ && window.__TAURI__.event;
  const orb = document.getElementById('orb');

  // الحالة تُقال بالحركة واللون فوق صورته، لا بحرف يكتب عليها.
  const STATES = { idle: 1, listening: 1, screen: 1, reading: 1, thinking: 1, speaking: 1, error: 1 };

  function setState(next) {
    document.body.dataset.state = next;
  }

  async function boot() {
    if (!core) return;
    try {
      await core.invoke('status');
      setState('idle');
    } catch (error) {
      setState('error');
    }
    if (!evt) return;
    evt.listen('azm://status', ({ payload }) => setState(STATES[payload && payload.s] ? payload.s : 'idle'));
    evt.listen('azm://answer', () => setState('idle'));
    evt.listen('azm://error', () => setState('error'));
    evt.listen('azm://speaking', ({ payload }) => setState(payload && payload.on ? 'speaking' : 'idle'));
    evt.listen('azm://visibility', ({ payload }) => {
      if (!payload || !payload.open) setState('idle');
    });
  }

  // السحب يبدأ فورًا من أي نقطة في الفقاعة، والضغط الذي لا يتحرك هو نفسه من يفتح اللوحة.
  window.makeDraggable(orb, 'bubble', () => core && core.invoke('toggle_panel'));

  boot();
})();
