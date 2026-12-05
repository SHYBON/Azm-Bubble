(() => {
  // Opening ui/panel.html in a plain browser must still lay out, so the bridge is optional.
  const tauri = window.__TAURI__;
  const core = tauri ? tauri.core : { invoke: async (cmd) => { throw new Error('no-bridge:' + cmd); } };
  const evt = tauri ? tauri.event : { listen: async () => () => {} };

  const el = (id) => document.getElementById(id);
  const log = el('log');
  const input = el('text');

  const PRESETS = [
    { id: 'groq', name: 'Groq — سريع جدًا', baseUrl: 'https://api.groq.com/openai/v1', model: 'llama-3.3-70b-versatile', hint: 'console.groq.com ← API Keys', vision: 'has vision models' },
    { id: 'google', name: 'Google AI Studio — Gemini', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', model: 'gemini-2.5-flash', hint: 'aistudio.google.com ← Get API key', vision: 'has vision models' },
    { id: 'deepseek', name: 'DeepSeek', baseUrl: 'https://api.deepseek.com/v1', model: 'deepseek-chat', hint: 'platform.deepseek.com ← API Keys', vision: 'text only' },
    { id: 'moonshot', name: 'Kimi (Moonshot)', baseUrl: 'https://api.moonshot.ai/v1', model: 'kimi-k2.6', hint: 'platform.moonshot.ai ← API Keys', vision: 'some models see images' },
    { id: 'xai', name: 'xAI Grok', baseUrl: 'https://api.x.ai/v1', model: 'grok-4', hint: 'console.x.ai ← API Keys', vision: 'has vision models' },
    { id: 'cerebras', name: 'Cerebras — أسرع استنتاج', baseUrl: 'https://api.cerebras.ai/v1', model: 'llama-3.1-70b', hint: 'cloud.cerebras.ai ← API Keys', vision: 'text only' },
    { id: 'mistral', name: 'Mistral AI', baseUrl: 'https://api.mistral.ai/v1', model: 'mistral-large-latest', hint: 'console.mistral.ai ← API Keys', vision: 'has vision models' },
    { id: 'openrouter', name: 'OpenRouter — موديلات كثيرة', baseUrl: 'https://openrouter.ai/api/v1', model: 'google/gemini-2.5-flash', hint: 'openrouter.ai ← Keys', vision: 'depends on model' },
    { id: 'custom', name: 'مخصص (رابطك)', baseUrl: '', model: '', hint: 'رابطك أنت — ما عدا OpenAI', vision: 'depends' },
  ];

  const PERSONA_TONE = {
    rabeen: '🧊 رزين',
    nashit: '⚡ نشِط',
    naeis: '😴 ناعس',
  };

  // rate/pitch mirrors voice::tone() in Rust so the device voice keeps the same persona.
  const TONE = { rabeen: [-1, 0], nashit: [3, 2], naeis: [-4, -3] };

  const TASKS = {
    sum: { ask: 'لخّص ما تراه أمامك في ثلاث نقاط قصيرة، وأهم نقطة أولًا.' },
    translate: { ask: 'ترجم النص الظاهر أمامك: إلى العربية إن كان إنجليزيًا، وإلى الإنجليزية إن كان عربيًا.' },
    reply: { ask: 'اكتب ردًا جاهزًا أنسخه وألصقه، مبنيًا على النص الظاهر أمامك، بلا مقدّمات.' },
    explain: { ask: 'اشرح ما تراه أمامك نقطة نقطة بأسلوب مبسّط وعملي.' },
  };

  const isMobileUA = /android|iphone|ipad|mobile/i.test(navigator.userAgent);

  // بنية اللوحة: قائمة جانبية برقم، والاسم والعنوان يظهرون في الشريط
  const SECTIONS = {
    home: { n: '٠١', name: 'الرئيسية', title: 'فقاعة عائمة فوق شاشتك.' },
    voice: { n: '٠٢', name: 'الصوت', title: 'صوتك أنت، لا صوت افتراضي.' },
    tasks: { n: '٠٣', name: 'المهام', title: 'تشير عليها، عزم يسأل عنها.' },
    memory: { n: '٠٤', name: 'الذاكرة', title: 'يذكر ما تخبّره له.' },
    setup: { n: '٠٥', name: 'الإعدادات', title: 'مزوّدك ومفتاحك، على جهازك.' },
  };

  function showSection(key) {
    const sec = SECTIONS[key] ? key : 'home';
    document.body.dataset.sec = sec;
    el('sectionName').textContent = SECTIONS[sec].name;
    el('eyebrow').textContent = SECTIONS[sec].n + ' · ' + SECTIONS[sec].name;
    el('secTitle').textContent = SECTIONS[sec].title;
    for (const btn of document.querySelectorAll('#rail button')) {
      btn.classList.toggle('on', btn.dataset.sec === sec);
    }
    if (sec === 'voice') probeVoice();
  }

  function toast(text, kind) {
    const box = el('toast');
    if (!box) return;
    box.textContent = text;
    box.dataset.kind = kind || 'ok';
    box.hidden = false;
    clearTimeout(toast.timer);
    toast.timer = setTimeout(() => {
      box.hidden = true;
    }, 4200);
  }

  const state = {
    cfg: {
      baseUrl: '',
      model: '',
      persona: 'rabeen',
      autoSpeak: false,
      gaming: false,
      screenOn: false,
      memoryOn: true,
      shortcut: 'Ctrl+Alt+Space',
    },
    screen: false,
    screenSeeded: false,
    busy: false,
    stream: null,
    image: null,
    imageName: '',
    pendingTask: null,
    warnedVoice: false,
    probedVoice: false,
  };

  const isDesktop = () => (state.cfg.platform || (isMobileUA ? 'mobile' : 'desktop')) !== 'mobile';

  if (isMobileUA) document.body.dataset.platform = 'mobile';

  function line(kind, text) {
    const node = document.createElement('div');
    node.className = 'msg ' + kind;
    node.textContent = text;
    log.appendChild(node);
    log.scrollTop = log.scrollHeight;
    return node;
  }

  function setState(next) {
    document.body.dataset.state = next;
    const words = {
      idle: 'جاهز',
      listening: 'يستمع',
      screen: 'يمسك شاشتك',
      reading: 'يقرأ الصورة',
      thinking: 'يحلل',
      speaking: 'يتكلم',
      error: 'خطأ',
    };
    el('statusLine').textContent = words[next] || next;
    const color = next === 'error' ? 'var(--rose)' : next === 'idle' ? 'var(--accent)' : 'var(--amber)';
    el('dot').style.background = color;
    el('dot').style.boxShadow = '0 0 8px ' + color;
    el('stop').hidden = next === 'idle' || next === 'error';
  }

  function busy(on) {
    state.busy = on;
    el('send').disabled = on;
    el('send').textContent = on ? '…' : '↵';
    for (const chip of document.querySelectorAll('#tasks button')) chip.disabled = on;
    setState(on ? 'thinking' : 'idle');
  }

  /* ---------------- speech ---------------- */

  function isArabic(text) {
    let ar = 0;
    let en = 0;
    for (const ch of text) {
      if (/[؀-ۿ]/.test(ch)) ar += 1;
      else if (/[A-Za-z]/.test(ch)) en += 1;
    }
    return ar >= en;
  }

  function deviceSpeak(text, persona) {
    const synth = window.speechSynthesis;
    if (!synth) {
      if (!state.warnedVoice) {
        state.warnedVoice = true;
        line('note', 'جهازك ما يعطي صوتًا من داخل التطبيق — عزم يكتب ردوده فقط.');
      }
      return;
    }
    synth.cancel();
    const utter = new SpeechSynthesisUtterance(text);
    const arabic = isArabic(text);
    utter.lang = arabic ? 'ar-SA' : 'en-US';
    const tone = TONE[persona] || TONE.rabeen;
    utter.rate = Math.min(1.6, Math.max(0.6, 1 + tone[0] * 0.12));
    utter.pitch = Math.min(1.6, Math.max(0.5, 1 + tone[1] * 0.12));
    const voices = synth.getVoices() || [];
    const want = arabic ? 'ar' : 'en';
    const match = voices.find((v) => (v.lang || '').toLowerCase().startsWith(want));
    if (match) utter.voice = match;
    if (arabic && !match) {
      line('note', isMobileUA
        ? 'ما فيه صوت عربي في الجهاز — أضفه من الإعدادات ← اللغة ← تحويل النص إلى كلام، وإلا ستُقرأ العربية بحروف إنجليزية.'
        : 'ما فيه صوت عربي على الجهاز — سيُقرأ بحرف إنجليزي. ثبّت حزمة العربية لتسمع نايف.');
    }
    utter.onstart = () => setState('speaking');
    utter.onend = () => {
      if (document.body.dataset.state === 'speaking') setState('idle');
    };
    utter.onerror = () => setState('idle');
    synth.speak(utter);
  }

  async function say(text, persona) {
    if (!text) return;
    const voice = state.cfg.voice || {};
    if (voice.ready) {
      try {
        await core.invoke('speak_text', { text, persona: persona || state.cfg.persona });
        return;
      } catch (error) {
        line('note', 'النطق المحلي: ' + String(error));
      }
    }
    deviceSpeak(text, persona || state.cfg.persona);
  }

  /* ---------------- paint ---------------- */

  function stat(ok, big, small, fallback) {
    return '<b>' + (ok ? big : '✕') + '</b>' + (ok ? small : fallback || '');
  }

  // أي مصدر صوت يُسمع الآن — يكتب الحقيقة، بما فيها سبب الرجوع للنايف
  function voiceNote(voice, clone) {
    if (voice.via === 'clone') {
      return 'صوتك المستنسخ من عيّناتك (' + (clone.model || 'XTTS-v2') + ') عبر ' + (clone.url || voice.url || 'خادم جهازك') + '.';
    }
    if (!isDesktop()) {
      return 'على الجوال صوت جهازك بنفس نبرة الشخصية — الاستنسخة تحتاج خادم الصوت على كمبيوتر.';
    }
    if (voice.via === 'sapi') {
      return 'نايف (Naayf) المحلي: ' + (clone.note || 'خادم الصوت المستنسخ ما رّد — شغّله لتسمع صوتك.');
    }
    if (window.speechSynthesis) {
      return 'عزم يقرأ على صوت جهازك الآن — ما فيه نايف ولا خادم استنساخ على هذا الجهاز.';
    }
    return 'ما فيه مصدر صوت محلي جاهز — شغّل خادم الاستنساخ أو ثبّت صوتًا عربيًا في النظام.';
  }

  // اسأل المحرك عن خادم صوتك المستنسخ — يحدّث البطاقة ولا يعطّل اللوحة لو مطفأ
  async function probeVoice() {
    if (!isDesktop()) return;
    try {
      state.cfg.voice = Object.assign(state.cfg.voice || {}, await core.invoke('voice_probe'));
      state.probedVoice = true;
    } catch (error) {
      state.cfg.voice = Object.assign(state.cfg.voice || {}, {
        clone: { ready: false, note: 'المحرك ما ردّ: ' + String(error) },
      });
    }
    paint();
  }

  function paintNotes() {
    const box = el('notes');
    if (!box) return;
    const list = state.cfg.noteList || [];
    box.innerHTML = '';
    if (!list.length) {
      const empty = document.createElement('p');
      empty.className = 'noteEmpty';
      empty.textContent = 'لا ملاحظات بعد. اللي تخزّنه هنا يحضر مع عزم في ردوده القادمة.';
      box.appendChild(empty);
      return;
    }
    for (const note of list) {
      const item = document.createElement('div');
      item.className = 'noteItem';
      const text = document.createElement('span');
      text.textContent = note.text;
      const drop = document.createElement('button');
      drop.className = 'mini';
      drop.title = 'احذفها';
      drop.textContent = '✕';
      drop.addEventListener('click', async () => {
        const keep = list.filter((n) => n !== note).map((n) => n.text);
        try {
          await core.invoke('clear_notes');
          for (const one of keep) {
            state.cfg = Object.assign(state.cfg, await core.invoke('save_note', { text: one }));
          }
        } catch (error) {
          line('note', 'ما حذف: ' + String(error));
        }
        paint();
      });
      item.appendChild(text);
      item.appendChild(drop);
      box.appendChild(item);
    }
  }

  function paintImg() {
    const tag = el('imgTag');
    if (!tag) return;
    tag.hidden = !state.image;
    if (state.image) {
      const kb = Math.round((state.image.length / 1024) * 10) / 10;
      el('imgName').textContent = (state.imageName || 'صورة') + ' · ' + kb + 'KB';
    }
  }

  // كل بطاقة تكتب حالتها الحقيقية: المفتاح يغيّر الإعداد، والسطر يقول ماذا سيصير.
  function paintCaps() {
    const cap = (boxId, noteId, on, live, off) => {
      const box = el(boxId);
      if (box) box.checked = !!on;
      const note = el(noteId);
      if (!note) return;
      note.textContent = (on ? 'يعمل · ' : 'متوقف · ') + (on ? live : off);
      note.classList.toggle('live', !!on);
      note.classList.toggle('dead', !on);
    };
    cap('capScreen', 'capScreenNote', state.cfg.screenOn, 'تُلتقط مع كل سؤال', 'تُرسل فقط حين تضغط «شاشة»');
    cap('capMemory', 'capMemoryNote', state.cfg.memoryOn, 'ملاحظاتك تُقرأ مع السؤال', 'ملاحظاتك مطوية عن السؤال');
    cap('capSpeak', 'capSpeakNote', state.cfg.autoSpeak, 'يقرأ كل رد', 'لا يقرأ إلا بالطلب');
    cap('capGaming', 'capGamingNote', state.cfg.gaming, 'رد من سطر بصوت عالٍ', 'ردود عادية على الشاشة');
    const stt = state.cfg.stt || {};
    const sttNote = el('capSttNote');
    if (sttNote) {
      sttNote.textContent = stt.ready ? 'يعمل' : 'غير مفعّل — ' + (stt.note || 'لا ميكروفون في هذه النسخة');
      sttNote.classList.toggle('live', !!stt.ready);
      sttNote.classList.toggle('warn', !stt.ready);
    }
  }

  function paint() {
    document.body.dataset.platform = state.cfg.platform || (isMobileUA ? 'mobile' : 'desktop');
    document.body.dataset.setup = state.cfg.missing ? '1' : '0';
    el('warn').textContent = state.cfg.missing || '';
    el('baseUrl').value = state.cfg.baseUrl || '';
    el('model').value = state.cfg.model || '';
    el('voiceUrl').value = state.cfg.voiceUrl || '';
    el('shortcut').value = state.cfg.shortcut || 'Ctrl+Alt+Space';
    el('screen').classList.toggle('on', state.screen);
    el('speak').classList.toggle('on', !!state.cfg.autoSpeak);
    el('gaming').classList.toggle('on', !!state.cfg.gaming);
    if (!state.screenSeeded) {
      // البطاقة هي الافتراضي المحفوظ، ورقاقة «شاشة» فوق سؤال واحد فقط.
      state.screen = !!state.cfg.screenOn;
      state.screenSeeded = true;
    }
    paintCaps();
    el('attachBtn').classList.toggle('on', !!state.image);
    for (const chip of document.querySelectorAll('#personas button')) {
      chip.classList.toggle('on', chip.dataset.persona === (state.cfg.persona || 'rabeen'));
    }

    const blind = state.cfg.provider && state.cfg.provider.vision === false;
    for (const id of ['screen', 'attachBtn']) {
      el(id).dataset.blind = blind ? '1' : '0';
      el(id).title = blind
        ? 'الموديل الحالي ما يشوف الصور — بدّله من الإعدادات'
        : id === 'screen'
          ? 'يلتقط شاشتك ويرسلها مع سؤالك'
          : 'صورة من جهازك يسأل عنها عزم';
    }

    const memory = state.cfg.memory || {};
    el('statMemory').innerHTML = stat(
      memory.loaded,
      memory.entries || 0,
      'مدخل معرفة' + (memory.doors ? ' · ' + memory.doors + ' باب' : ''),
      'لا ملف معرفة لعزم'
    );
    const voice = state.cfg.voice || {};
    const clone = voice.clone || {};
    const viaName = { clone: 'مستنسخ', sapi: 'NAAYF', device: 'جهاز' }[voice.via] || '—';
    el('statVoice').innerHTML = voice.ready
      ? stat(true, viaName, voice.via === 'clone' ? clone.label || 'صوتك من عيّناتك'
        : voice.via === 'sapi' ? 'عربي + إنجليزي بنفس النبرة'
        : 'صوت النظام')
      : stat(!!window.speechSynthesis, 'جهاز', isDesktop() ? 'صوت النظام بدل SAPI' : 'صوت أندرويد');
    el('voiceSource').textContent = voiceNote(voice, clone);
    const provider = state.cfg.provider || {};
    el('statProvider').innerHTML =
      '<b>' + (provider.model ? (provider.hasKey ? '✓' : '⚙') : '✕') + '</b>' +
      (provider.model
        ? provider.model + (state.cfg.inherited ? ' · من عزم' : provider.hasKey ? ' · مفتاح' : ' · بلا مفتاح')
        : 'غير مضبوط');
    el('statCapture').innerHTML = isDesktop()
      ? stat(state.cfg.capture && state.cfg.capture.ready, 'GDI', 'لقطة محلية')
      : '<b>✕</b>على الجوال: أرفق صورة';

    el('noteCount').textContent = state.cfg.notes || 0;
    paintNotes();
    paintImg();
  }

  async function pushSettings() {
    try {
      const next = await core.invoke('save_settings', {
        baseUrl: el('baseUrl').value,
        model: el('model').value,
        persona: state.cfg.persona,
        autoSpeak: !!state.cfg.autoSpeak,
        shortcut: el('shortcut').value,
        voiceUrl: el('voiceUrl').value,
        gaming: state.cfg.gaming,
        screenOn: !!state.cfg.screenOn,
        quietNotes: !state.cfg.memoryOn,
      });
      state.cfg = Object.assign(state.cfg, next);
      paint();
    } catch (error) {
      line('note', 'ما حفظ: ' + String(error));
    }
  }

  function seedPresets() {
    const box = el('preset');
    for (const p of PRESETS) {
      const opt = document.createElement('option');
      opt.value = p.id;
      opt.textContent = p.name;
      box.appendChild(opt);
    }
    box.addEventListener('change', () => {
      const hit = PRESETS.find((p) => p.id === box.value);
      if (!hit) return;
      el('baseUrl').value = hit.baseUrl;
      el('model').value = hit.model;
      const fine = el('presetVision');
      fine.dataset.vision = hit.vision;
      fine.title = 'رؤية الصور: ' + hit.vision;
      fine.textContent = 'رؤية الصور عند هذا المزوّد: ' + hit.vision + '.';
    });
  }

  /* ---------------- asking ---------------- */

  async function ask(text, useScreen) {
    if (!text || state.busy) return;
    input.value = '';
    line('me', text);
    state.stream = null;
    const withScreen = !!useScreen && isDesktop();
    const image = state.image;
    busy(true);
    if (withScreen || image) setState('reading');
    try {
      await core.invoke('ask', { text, withScreen, image });
    } catch (error) {
      if (!state.stream) line('note', 'لم يصل رد: ' + String(error));
      busy(false);
    }
  }

  async function send(event) {
    if (event) event.preventDefault();
    await ask(input.value.trim(), state.screen);
  }

  async function runTask(key, opts) {
    const task = TASKS[key];
    if (!task || state.busy) return;
    if (!state.image && !isDesktop()) {
      if (opts && opts.skipPicker) return;
      state.pendingTask = key;
      line('note', 'هذه المهمة تحتاج صورة على الجوال — اختر صورة وأنا أبدأ.');
      el('attach').click();
      return;
    }
    if (!state.image && isDesktop()) {
      state.screen = true;
      paint();
    }
    await ask(task.ask, !state.image);
  }

  function appendDelta(part) {
    if (!state.stream) state.stream = line('ai', '');
    state.stream.textContent += part;
    log.scrollTop = log.scrollHeight;
  }

  async function saveNote() {
    const box = el('note');
    const text = box.value.trim();
    if (!text) return;
    try {
      state.cfg = Object.assign(state.cfg, await core.invoke('save_note', { text }));
      box.value = '';
      paint();
    } catch (error) {
      line('note', 'ما حفظت الملاحظة: ' + String(error));
    }
  }

  /* ---------------- boot ---------------- */

  async function boot() {
    seedPresets();
    showSection(document.body.dataset.sec || 'home');

    try {
      state.cfg = Object.assign(state.cfg, await core.invoke('status'));
    } catch (error) {
      line('note', 'الفقاعة ما اتصلت بالمحرك: ' + String(error));
    }
    document.body.dataset.platform = state.cfg.platform || (isMobileUA ? 'mobile' : 'desktop');
    paint();

    const hot = state.cfg.shortcutState || {};
    const keys = hot.keys || state.cfg.shortcut || 'Ctrl+Alt+Space';
    const call = hot.active === false
      ? ''
      : '<br />نادِ من أي برنامج: ' + keys;
    log.innerHTML = isDesktop()
      ? '<div class="msg empty"><b>عزم فوق شاشتك</b>اكتب سؤالك، أو فعّل «شاشة» ليسأل عن اللي قدامك، أو اختر مهمة من القسم الثالث.' +
        call +
        '</div>'
      : '<div class="msg empty"><b>عزم معك</b>اكتب سؤالك، أو أرفق «صورة» وسألك عنها، أو اختر مهمة جاهزة.<br />النطق بصوت جهازك، بنفس نبرة سطح المكتب.</div>';

    await Promise.all([
      evt.listen('azm://status', ({ payload }) => {
        if (!payload) return;
        if (payload.s === 'idle' && state.busy) return;
        setState(payload.s);
      }),
      evt.listen('azm://delta', ({ payload }) => {
        if (payload && payload.t) appendDelta(payload.t);
      }),
      evt.listen('azm://answer', ({ payload }) => {
        if (!payload || !payload.t) return;
        const where = state.image ? 'صورة + ' : state.screen ? 'شاشة + ' : '';
        if (state.stream) {
          state.stream.textContent = payload.t;
          if (payload.blocked) state.stream.classList.add('blocked');
          const meta = document.createElement('span');
          meta.className = 'meta';
          meta.textContent = where + payload.t.length + ' حرف';
          state.stream.appendChild(meta);
          state.stream = null;
        } else {
          const node = line('ai', payload.t);
          if (payload.blocked) node.classList.add('blocked');
        }
        log.scrollTop = log.scrollHeight;
        busy(false);
        if (payload.speak) setState('speaking');
      }),
      evt.listen('azm://error', ({ payload }) => {
        const m = 'خطأ: ' + (payload && payload.m ? payload.m : 'غير معروف');
        line('note', m);
        toast(m, 'bad');
        busy(false);
        setState('error');
      }),
      evt.listen('azm://need-setup', ({ payload }) => {
        showSection('setup');
        toast((payload && payload.m) || 'أكمل الإعدادات أول', 'bad');
        busy(false);
      }),
      evt.listen('azm://notice', ({ payload }) => {
        if (!payload || !payload.m) return;
        line('note', payload.m);
        toast(payload.m);
      }),
      evt.listen('azm://speaking', ({ payload }) => {
        if (payload && payload.on) setState('speaking');
        else if (document.body.dataset.state === 'speaking') setState('idle');
        if (!payload || payload.on) return;
        const voice = state.cfg.voice || {};
        if (payload.via) voice.via = payload.via;
        if (payload.via === 'clone') voice.ready = true;
        state.cfg.voice = voice;
        if (payload.fallback) toast('الاستنسخة ما رّدّت (' + payload.fallback + ') — نطقتُ بنايف.', 'bad');
        paint();
      }),
      evt.listen('azm://voice', ({ payload }) => {
        if (!payload) return;
        state.cfg.voice = payload;
        paint();
      }),
      evt.listen('azm://visibility', ({ payload }) => {
        if (payload && payload.open) setTimeout(() => input.focus(), 60);
      }),
    ]);

    el('ask').addEventListener('submit', send);
    el('close').addEventListener('click', () => core.invoke('close_panel'));
    for (const btn of document.querySelectorAll('#rail button')) {
      btn.addEventListener('click', () => showSection(btn.dataset.sec));
    }
    el('save').addEventListener('click', async () => {
      const key = el('key').value.trim();
      if (key) {
        try {
          state.cfg = Object.assign(state.cfg, await core.invoke('save_key', { key }));
          el('key').value = '';
        } catch (error) {
          line('note', 'المفتاح ما حفظ: ' + String(error));
        }
      }
      await pushSettings();
      line('note', 'حفظت. ' + (state.cfg.missing || 'كل شي جاهز.'));
    });
    el('stop').addEventListener('click', () => {
      core.invoke('stop_turn');
      if (window.speechSynthesis) window.speechSynthesis.cancel();
      busy(false);
    });
    el('screen').addEventListener('click', () => {
      state.screen = !state.screen;
      paint();
    });
    el('speak').addEventListener('click', () => {
      state.cfg.autoSpeak = !state.cfg.autoSpeak;
      paint();
      pushSettings();
    });
    el('gaming').addEventListener('click', () => {
      state.cfg.gaming = !state.cfg.gaming;
      paint();
      pushSettings();
      line(
        'note',
        state.cfg.gaming
          ? 'وضع الألعاب: ردّ من سطر، يُقرأ بصوت عالٍ، واللوحة تختفي بعد الرد.'
          : 'رجعنا للوضع العادي.'
      );
    });
    el('attachBtn').addEventListener('click', () => el('attach').click());
    el('imgDrop').addEventListener('click', () => {
      state.image = null;
      state.imageName = '';
      el('attach').value = '';
      paint();
    });
    const CAPS = {
      capScreen: () => {
        state.cfg.screenOn = el('capScreen').checked;
        state.screen = state.cfg.screenOn;
      },
      capMemory: () => {
        state.cfg.memoryOn = el('capMemory').checked;
      },
      capSpeak: () => {
        state.cfg.autoSpeak = el('capSpeak').checked;
      },
      capGaming: () => {
        state.cfg.gaming = el('capGaming').checked;
      },
    };
    for (const id in CAPS) {
      el(id).addEventListener('change', async () => {
        CAPS[id]();
        paint();
        await pushSettings();
      });
    }
    el('startChat').addEventListener('click', () => {
      el('text').focus();
    });
    el('attach').addEventListener('change', (event) => {
      const file = event.target.files && event.target.files[0];
      if (!file) return;
      if (!/^image\//.test(file.type || '')) {
        line('note', 'الملف ليس صورة: ' + file.name);
        return;
      }
      const reader = new FileReader();
      reader.onerror = () => line('note', 'ما قدرت أقرأ الملف.');
      reader.onload = () => {
        const data = String(reader.result || '');
        if (data.length > 6800000) {
          line('note', 'الصورة كبيرة (' + Math.round(data.length / 1048576) + 'MB) — جرّب أصغر.');
          return;
        }
        state.image = data;
        state.imageName = file.name;
        paint();
        const task = state.pendingTask;
        state.pendingTask = null;
        if (task) runTask(task, { skipPicker: true });
        else line('note', 'أرفقتها — اسأل عزم عنها الآن.');
      };
      reader.readAsDataURL(file);
    });
    for (const chip of document.querySelectorAll('#tasks button')) {
      chip.addEventListener('click', () => runTask(chip.dataset.task));
    }
    el('noteSave').addEventListener('click', saveNote);
    el('note').addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        saveNote();
      }
    });
    el('notesClear').addEventListener('click', async () => {
      try {
        state.cfg = Object.assign(state.cfg, await core.invoke('clear_notes'));
        paint();
        line('note', 'فرّغت ملاحظات الفقاعة.');
      } catch (error) {
        line('note', 'ما فرّغ: ' + String(error));
      }
    });

    for (const chip of document.querySelectorAll('#personas button')) {
      chip.addEventListener('click', () => {
        state.cfg.persona = chip.dataset.persona;
        paint();
        pushSettings();
        say('تمام، أنا ' + PERSONA_TONE[chip.dataset.persona].replace(/^\S+\s/, ''), chip.dataset.persona);
      });
    }
    el('voiceUrl').addEventListener('change', async () => {
      await pushSettings();
      await probeVoice();
    });
    el('testVoice').addEventListener('click', async () => {
      await probeVoice();
      say(
        isDesktop()
          ? 'هذا صوت عزم — المستنسخ إن كان خادمك شغالًا، ونايف إن لم يكن.'
          : 'هذا صوت عزم على جهازك، بنفس النبرة.',
        state.cfg.persona
      );
    });
    el('testScreen').addEventListener('click', async () => {
      const out = await core.invoke('probe_screen');
      line(
        'note',
        out.ok
          ? 'لقطة نجحت: ' + out.width + '×' + out.height + ' · ' + Math.round(out.chars / 1024) + 'KB'
          : 'لقطة فشلت: ' + out.error
      );
    });

    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') core.invoke('close_panel');
      if (
        event.key === 'Enter' &&
        !event.shiftKey &&
        document.activeElement !== input &&
        document.activeElement !== el('note')
      ) {
        input.focus();
      }
    });

    if (window.speechSynthesis) window.speechSynthesis.onvoiceschanged = () => paint();

    setTimeout(() => input.focus(), 120);
  }

  boot();
})();
