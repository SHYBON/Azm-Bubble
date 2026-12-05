/* Both windows are borderless, so nothing is going to move them for us: the page
follows the pointer and the engine decides where the window may actually land.
A press that never travelled stays a click, which is how the orb still opens. */
(() => {
  const core = window.__TAURI__ && window.__TAURI__.core;
  if (!core) {
    window.makeDraggable = () => false;
    return;
  }

  const TRAVEL = 4; // physical pixels before a press becomes a drag

  window.makeDraggable = function makeDraggable(target, label, onTap) {
    if (!target) return false;
    let spot = null;
    let press = null;
    let queued = null;
    let frame = 0;

    core
      .invoke('window_spot', { label })
      .then((v) => {
        if (v && typeof v.x === 'number') spot = v;
      })
      .catch(() => {});

    const flush = () => {
      frame = 0;
      if (!press || !queued) return;
      const want = queued;
      queued = null;
      core
        .invoke('move_window', { label, x: want[0], y: want[1] })
        .then((v) => {
          if (!press || !v || typeof v.x !== 'number') return;
          // The engine may have stopped the window at a screen edge: shift our own
          // origin by what it refused, so pulling back moves it at once.
          press.x += v.x - want[0];
          press.y += v.y - want[1];
          press.scale = v.scale || press.scale;
          spot = v;
        })
        .catch(() => {});
    };

    target.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || !spot) return;
      if (event.target.closest('button, input, select, textarea, a, label, .no-drag')) return;
      try {
        target.setPointerCapture(event.pointerId);
      } catch (error) {
        /* capture is a convenience, not a requirement */
      }
      press = { sx: event.screenX, sy: event.screenY, x: spot.x, y: spot.y, scale: spot.scale || 1, moved: false };
      document.body.dataset.drag = 'on';
    });

    target.addEventListener('pointermove', (event) => {
      if (!press) return;
      const dx = Math.round((event.screenX - press.sx) * press.scale);
      const dy = Math.round((event.screenY - press.sy) * press.scale);
      if (!press.moved && Math.abs(dx) + Math.abs(dy) < TRAVEL) return;
      press.moved = true;
      queued = [press.x + dx, press.y + dy];
      if (!frame) frame = requestAnimationFrame(flush);
    });

    const release = () => {
      if (!press) return;
      const moved = press.moved;
      press = null;
      queued = null;
      delete document.body.dataset.drag;
      if (moved) {
        core.invoke('end_move', { label }).catch(() => {});
      } else if (onTap) {
        onTap();
      }
    };

    target.addEventListener('pointerup', release);
    target.addEventListener('pointercancel', release);
    return true;
  };
})();
