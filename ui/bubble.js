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
      const st = await core.invoke('status');
      setState(st.missing ? 'idle' : 'idle');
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

  // A short press opens the panel; holding the orb hands it to the OS drag loop.
  let held = null;
  let moved = false;

  orb.addEventListener('pointerdown', () => {
    moved = false;
    setState('listening');
    held = setTimeout(() => {
      moved = true;
      core && core.invoke('start_drag');
    }, 190);
  });

  const release = () => {
    if (held) {
      clearTimeout(held);
      held = null;
    }
    if (!moved && core) core.invoke('toggle_panel');
    setState('idle');
  };

  orb.addEventListener('pointerup', release);
  orb.addEventListener('pointercancel', () => {
    if (held) clearTimeout(held);
    held = null;
    setState('idle');
  });

  boot();
})();
