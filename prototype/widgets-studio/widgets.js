(function (root, factory) {
  const presets =
    typeof module === 'object' && module.exports
      ? require('./presets.js')
      : root.LumiPresets;
  const icons =
    typeof module === 'object' && module.exports
      ? require('./icons.js')
      : root.LumiIcons;
  const api = factory(presets, icons);
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.LumiWidgets = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function (presets, icons) {
  'use strict';

  const WIDGET_META = Object.freeze([
    {
      id: 0,
      name: '艺术时钟',
      supportedSizes: ['small', 'medium', 'wide', 'banner'],
      variants: [
        { id: 'minimal_poster', name: '巨幕极简' },
        { id: 'mechanical_flip', name: '机械翻页' },
        { id: 'swiss_analog', name: '瑞士表盘' },
        { id: 'editorial_serif', name: '杂志衬线' },
      ],
    },
    {
      id: 1,
      name: '音乐唱片',
      supportedSizes: ['banner', 'small', 'medium', 'square'],
      variants: [
        { id: 'vinyl', name: '黑胶唱片' },
        { id: 'frosted_album', name: '磨砂封面' },
        { id: 'lyric_focus', name: '歌词焦点' },
      ],
    },
    {
      id: 2,
      name: '硬件监控',
      supportedSizes: ['small', 'medium', 'wide'],
      variants: [
        { id: 'sparkline', name: '微趋势曲线' },
        { id: 'precision_gauges', name: '精密仪表' },
      ],
    },
    {
      id: 3,
      name: '倒数日与便签',
      supportedSizes: ['small', 'medium', 'square'],
      variants: [{ id: 'milestone', name: '里程碑' }],
    },
    {
      id: 4,
      name: '极简日历',
      supportedSizes: ['small', 'square'],
      variants: [{ id: 'tear_page', name: '经典历页' }],
    },
    {
      id: 5,
      name: '天气与环境',
      supportedSizes: ['small', 'medium', 'square'],
      variants: [{ id: 'solar_arc', name: '日轨气象' }],
    },
    {
      id: 6,
      name: '外设电量',
      supportedSizes: ['small', 'medium'],
      variants: [{ id: 'device_rack', name: '设备栈' }],
    },
    {
      id: 7,
      name: '今日待办',
      supportedSizes: ['medium', 'square'],
      variants: [{ id: 'clean_list', name: '清爽清单' }],
    },
    {
      id: 8,
      name: '陪伴微光',
      supportedSizes: ['small', 'medium'],
      variants: [{ id: 'persona_card', name: '微光卡片' }],
    },
  ]);

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function pad2(n) {
    return String(n).padStart(2, '0');
  }

  function buildSparklineSvg(values, w, h, strokeColor, fillAllowed, monochrome, uniqueKey) {
    const pts = (values || []).filter((v) => Number.isFinite(v));
    if (pts.length < 2) return '';
    const min = Math.min(...pts) * 0.8;
    const max = Math.max(...pts, min + 10);
    const coords = pts.map((v, i) => {
      const x = (i / (pts.length - 1)) * (w - 8) + 4;
      const y = h - 6 - ((v - min) / (max - min)) * (h - 14);
      return [Number(x.toFixed(1)), Number(y.toFixed(1))];
    });
    let d = `M ${coords[0][0]} ${coords[0][1]}`;
    for (let i = 1; i < coords.length; i++) {
      const [x0, y0] = coords[i - 1];
      const [x1, y1] = coords[i];
      const cx = Number(((x0 + x1) * 0.5).toFixed(1));
      d += ` C ${cx} ${y0}, ${cx} ${y1}, ${x1} ${y1}`;
    }
    const last = coords[coords.length - 1];
    const areaD = `${d} L ${last[0]} ${h - 2} L ${coords[0][0]} ${h - 2} Z`;
    const safeKey = String(uniqueKey || 'series').replace(/[^a-zA-Z0-9_-]/g, '_');
    const gradId = `sp_${safeKey}_${Math.round(w)}_${Math.round(h)}`;
    const areaMarkup =
      fillAllowed && !monochrome
        ? `<defs><linearGradient id="${gradId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${strokeColor}" stop-opacity="0.28"/><stop offset="100%" stop-color="${strokeColor}" stop-opacity="0"/></linearGradient></defs><path d="${areaD}" fill="url(#${gradId})"/>`
        : '';
    return `<svg class="w-spark" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true">${areaMarkup}<path d="${d}" fill="none" stroke="${strokeColor}" stroke-width="${monochrome ? 1.5 : 2}" stroke-linecap="round"/><circle cx="${last[0]}" cy="${last[1]}" r="${monochrome ? 2.2 : 3}" fill="${strokeColor}"/></svg>`;
  }

  function buildArcGaugeSvg(pct, size, strokeColor, trackColor, strokeW) {
    const r = (size - strokeW) * 0.5;
    const cx = size * 0.5;
    const cy = size * 0.5;
    const circ = 2 * Math.PI * r;
    const clamped = Math.max(0, Math.min(100, pct));
    const dash = ((clamped / 100) * circ).toFixed(1);
    return `<svg width="${size}" height="${size}" viewBox="0 0 ${size} ${size}" aria-hidden="true"><circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${trackColor}" stroke-width="${strokeW}"/><circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${strokeColor}" stroke-width="${strokeW}" stroke-linecap="round" stroke-dasharray="${dash} ${circ.toFixed(1)}" transform="rotate(-90 ${cx} ${cy})"/></svg>`;
  }

  function renderClock(card, theme, now) {
    const hh = pad2(now.getHours());
    const mm = pad2(now.getMinutes());
    const ss = pad2(now.getSeconds());
    const weekdays = ['星期日', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六'];
    const dateLine = `${now.getMonth() + 1}月${now.getDate()}日 · ${weekdays[now.getDay()]}`;
    const sz = card.sizeClass;
    const variant = card.styleVariant || 'minimal_poster';

    if (variant === 'swiss_analog') {
      const hAng = ((now.getHours() % 12) + now.getMinutes() / 60) * 30;
      const mAng = (now.getMinutes() + now.getSeconds() / 60) * 6;
      const sAng = now.getSeconds() * 6;
      const dialSize = sz === 'banner' ? 76 : sz === 'small' ? 122 : 126;
      let ticks = '';
      for (let i = 0; i < 60; i++) {
        const major = i % 5 === 0;
        const a = i * 6;
        ticks += `<line x1="60" y1="${major ? 7 : 9}" x2="60" y2="${major ? 14 : 12}" stroke="${theme.inkCss}" stroke-opacity="${major ? 0.82 : 0.28}" stroke-width="${major ? 1.8 : 0.9}" transform="rotate(${a} 60 60)"/>`;
      }
      const secondColor = theme.chartMode === 'monochrome_ink' ? theme.inkCss : theme.accentPalette.primary;
      const dial = `<svg width="${dialSize}" height="${dialSize}" viewBox="0 0 120 120" aria-hidden="true"><circle cx="60" cy="60" r="56" fill="none" stroke="${theme.hairlineRgba}" stroke-width="1"/>${ticks}<line x1="60" y1="64" x2="60" y2="30" stroke="${theme.inkCss}" stroke-width="3.2" stroke-linecap="round" transform="rotate(${hAng} 60 60)"/><line x1="60" y1="66" x2="60" y2="18" stroke="${theme.inkCss}" stroke-width="2.1" stroke-linecap="round" transform="rotate(${mAng} 60 60)"/><line x1="60" y1="70" x2="60" y2="15" stroke="${secondColor}" stroke-width="1.2" stroke-linecap="round" transform="rotate(${sAng} 60 60)"/><circle cx="60" cy="60" r="3" fill="${secondColor}"/></svg>`;
      if (sz === 'small') {
        return `<div class="wc wc-clock-analog-sm">${dial}</div>`;
      }
      return `<div class="wc wc-clock-analog-md">${dial}<div class="wc-analog-meta"><div class="wc-kicker">${dateLine}</div><div class="wc-analog-digital">${hh}:${mm}</div><div class="wc-sub">冬月十七 · 距离元旦 6 天</div></div></div>`;
    }

    if (variant === 'mechanical_flip') {
      const flipBox = (val) =>
        `<div class="wc-flip-unit" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}"><span class="wc-flip-num">${val}</span><span class="wc-flip-seam" style="background:${theme.hairlineRgba}"></span></div>`;
      return `<div class="wc wc-clock-flip wc-sz-${sz}"><div class="wc-flip-row">${flipBox(hh)}<span class="wc-flip-colon">:</span>${flipBox(mm)}${sz === 'wide' ? `<span class="wc-flip-sec">${ss}</span>` : ''}</div>${sz !== 'banner' ? `<div class="wc-flip-date">${dateLine}</div>` : ''}</div>`;
    }

    const isSerif = variant === 'editorial_serif';
    const fontClass = isSerif ? 'wc-font-serif' : 'wc-font-tabular';
    if (sz === 'banner') {
      return `<div class="wc wc-clock-banner"><div class="wc-time-lg ${fontClass}">${hh}:${mm}${card.showSeconds ? `<span class="wc-sec-inline">:${ss}</span>` : ''}</div><div class="wc-banner-date">${dateLine}</div></div>`;
    }
    if (sz === 'small') {
      return `<div class="wc wc-clock-small"><div class="wc-time-stack ${fontClass}"><div>${hh}</div><div>${mm}</div></div><div class="wc-sub">${now.getMonth() + 1}/${now.getDate()} ${weekdays[now.getDay()].slice(-1)}</div></div>`;
    }
    return `<div class="wc wc-clock-poster wc-sz-${sz}"><div class="wc-time-hero ${fontClass}">${hh}:${mm}${card.showSeconds ? `<span class="wc-sec-sup">${ss}</span>` : ''}</div><div class="wc-clock-meta" style="border-top-color:${theme.hairlineRgba}"><span>${dateLine}</span><span class="wc-sub">冬月十七 · 距元旦 6 天</span></div></div>`;
  }

  function renderMusic(card, state, theme) {
    const track = state.media.tracks[state.media.trackIndex % state.media.tracks.length];
    const sz = card.sizeClass;
    const variant = card.styleVariant || 'vinyl';
    const playing = Boolean(state.media.playing);
    const mono = theme.chartMode === 'monochrome_ink';
    const coverBg = mono
      ? `linear-gradient(135deg, ${theme.inkCss}, ${theme.mutedCss})`
      : `linear-gradient(135deg, ${track.palette[0]}, ${track.palette[1]})`;
    const playIcon = icons.renderIconSvg(playing ? 'pause' : 'play', { size: 14 });
    const prevIcon = icons.renderIconSvg('prev', { size: 13 });
    const nextIcon = icons.renderIconSvg('next', { size: 13 });
    const actions = [
      { actionId: 'music.prev', label: '上一曲' },
      { actionId: 'music.toggle', label: playing ? '暂停' : '播放' },
      { actionId: 'music.next', label: '下一曲' },
    ];

    const artMarkup =
      variant === 'vinyl'
        ? `<div class="wc-vinyl ${playing && !state.reducedMotion ? 'is-spinning' : ''}" style="--cover:${coverBg}"><div class="wc-vinyl-grooves"></div><div class="wc-vinyl-label" style="background:${coverBg}"></div><div class="wc-vinyl-hole"></div></div>`
        : `<div class="wc-album-art" style="background:${coverBg}">${icons.renderIconSvg('music', { size: 18, color: 'rgba(255,255,255,0.88)' })}</div>`;

    const controls = `<div class="wc-media-ctrls"><button type="button" class="wc-act-btn" data-action="music.prev" aria-label="上一曲">${prevIcon}</button><button type="button" class="wc-act-btn wc-act-primary" data-action="music.toggle" aria-label="${playing ? '暂停' : '播放'}" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}">${playIcon}</button><button type="button" class="wc-act-btn" data-action="music.next" aria-label="下一曲">${nextIcon}</button></div>`;
    const progressPct = Math.round(track.progress * 100);
    const progressBar = `<div class="wc-track-rail" style="background:${theme.hairlineRgba}"><div class="wc-track-fill" style="width:${progressPct}%;background:${theme.accentPalette.primary}"></div></div>`;

    if (sz === 'small') {
      return {
        actions: [actions[1]],
        html: `<div class="wc wc-music-sm"><div class="wc-music-sm-top">${artMarkup}<button type="button" class="wc-act-btn wc-act-primary" data-action="music.toggle" aria-label="${playing ? '暂停' : '播放'}" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}">${playIcon}</button></div><div class="wc-music-info"><div class="wc-title-clamp">${esc(track.title)}</div><div class="wc-sub-clamp">${esc(track.artist)}</div></div></div>`,
      };
    }
    if (sz === 'banner') {
      return {
        actions,
        html: `<div class="wc wc-music-banner">${artMarkup}<div class="wc-music-mid"><div class="wc-title-clamp">${esc(track.title)}</div><div class="wc-sub-clamp">${esc(track.artist)}</div></div>${controls}</div>`,
      };
    }
    const lyricBlock =
      sz === 'square'
        ? `<div class="wc-lyrics" style="border-top-color:${theme.hairlineRgba}"><div class="wc-lyric-active">光穿过玻璃落在桌面安静处</div><div class="wc-lyric-next">时间与微风都在慢半拍呼吸</div></div>`
        : variant === 'lyric_focus'
          ? `<div class="wc-lyrics wc-lyrics-compact" style="border-top-color:${theme.hairlineRgba}"><div class="wc-lyric-active">光穿过玻璃落在桌面安静处</div></div>`
          : '';
    return {
      actions,
      html: `<div class="wc wc-music-md wc-sz-${sz}"><div class="wc-music-row">${artMarkup}<div class="wc-music-body"><div class="wc-title-clamp">${esc(track.title)}</div><div class="wc-sub-clamp">${esc(track.artist)} · ${esc(track.album)}</div>${progressBar}<div class="wc-music-foot"><span class="wc-mono-xs">${playing ? '播放中' : '已暂停'}</span>${controls}</div></div></div>${lyricBlock}</div>`,
    };
  }

  function renderHardware(card, state, theme) {
    const hw = state.hardware;
    const mono = theme.chartMode === 'monochrome_ink';
    // 仅渲染真实采集到的有效指标，绝不画假 "—" 占位圆环
    const metrics = [
      { key: 'CPU', pct: hw.cpuPct, detail: '16 核 · 3.8 GHz', history: hw.cpuHistory, color: theme.accentPalette.primary },
      { key: '内存', pct: hw.memPct, detail: `${hw.memUsedGb} / ${hw.memTotalGb} GB`, history: hw.memHistory, color: theme.accentPalette.ok },
    ];
    if (Number.isFinite(hw.gpuPct)) {
      metrics.push({ key: 'GPU', pct: hw.gpuPct, detail: '硬件加速', history: hw.cpuHistory, color: theme.accentPalette.secondary });
    }
    const sz = card.sizeClass;
    const variant = card.styleVariant || 'sparkline';

    if (sz === 'small') {
      const m = metrics[0];
      return `<div class="wc wc-hw-sm"><div class="wc-hw-head">${icons.renderIconSvg('cpu', { size: 15, color: theme.mutedCss })}<span>CPU</span></div><div class="wc-hw-big wc-font-tabular">${m.pct}%</div>${buildSparklineSvg(m.history, 128, 40, m.color, !mono, mono, 'cpu_sm')}<div class="wc-sub">内存 ${hw.memPct}%</div></div>`;
    }

    if (variant === 'precision_gauges') {
      const items = metrics
        .map(
          (m) =>
            `<div class="wc-gauge-tile" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}"><div class="wc-gauge-ring">${buildArcGaugeSvg(m.pct, 58, m.color, theme.hairlineRgba, mono ? 3.5 : 5)}<span class="wc-gauge-val wc-font-tabular">${m.pct}%</span></div><div class="wc-gauge-meta"><div class="wc-label-strong">${m.key}</div><div class="wc-sub-clamp">${m.detail}</div></div></div>`
        )
        .join('');
      return `<div class="wc wc-hw-gauges wc-sz-${sz}">${items}</div>`;
    }

    const cols = metrics
      .map(
        (m, idx) =>
          `<div class="wc-spark-tile" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}"><div class="wc-spark-top"><span class="wc-sub">${m.key}</span><span class="wc-hw-num wc-font-tabular">${m.pct}%</span></div>${buildSparklineSvg(m.history, sz === 'wide' ? 210 : 132, 46, m.color, !mono, mono, `m${idx}`)}<div class="wc-mono-xs">${m.detail}</div></div>`
      )
      .join('');
    return `<div class="wc wc-hw-spark wc-sz-${sz}">${cols}</div>`;
  }

  function renderCountdown(card, state, theme) {
    const sz = card.sizeClass;
    const openTodos = state.todos.filter((t) => !t.done).slice(0, sz === 'square' ? 3 : 2);
    const memoHtml =
      sz === 'small'
        ? ''
        : `<div class="wc-memo-box" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}"><div class="wc-memo-head">${icons.renderIconSvg('pin', { size: 12, color: theme.mutedCss })}<span>置顶备忘</span></div>${openTodos
            .map((t) => `<div class="wc-memo-line">${esc(t.text)}</div>`)
            .join('')}</div>`;
    return `<div class="wc wc-countdown wc-sz-${sz}"><div class="wc-cd-top"><div class="wc-sub">距离 · ${esc(card.title || '专注当下')}</div><div class="wc-cd-days"><span class="wc-cd-num wc-font-tabular">25</span><span class="wc-sub">天</span></div></div>${memoHtml}</div>`;
  }

  function renderCalendar(card, state, theme, now) {
    const viewDate = new Date(now.getFullYear(), now.getMonth() + (state.calendarMonthOffset || 0), 1);
    const year = viewDate.getFullYear();
    const month = viewDate.getMonth() + 1;
    const sz = card.sizeClass;
    const weekdays = ['星期日', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六'];

    if (sz === 'small') {
      return {
        actions: [],
        html: `<div class="wc wc-cal-tear"><div class="wc-cal-tear-top"><span class="wc-cal-month" style="color:${theme.accentPalette.primary}">${month}月</span><span class="wc-sub">${weekdays[now.getDay()]}</span></div><div class="wc-cal-day-hero wc-font-tabular">${now.getDate()}</div><div class="wc-sub">冬月十七 · 晴</div></div>`,
      };
    }

    const firstWeekday = (viewDate.getDay() + 6) % 7; // 周一起始
    const daysInMonth = new Date(year, month, 0).getDate();
    const isCurrentMonth = year === now.getFullYear() && month === now.getMonth() + 1;
    let cells = '';
    for (let i = 0; i < firstWeekday; i++) cells += '<span class="wc-cal-cell is-empty"></span>';
    for (let d = 1; d <= daysInMonth; d++) {
      const isToday = isCurrentMonth && d === now.getDate();
      const todayStyle = isToday
        ? `background:${theme.accentPalette.primary};color:${theme.isLight ? '#ffffff' : '#0b0f19'};font-weight:700`
        : '';
      cells += `<span class="wc-cal-cell wc-font-tabular${isToday ? ' is-today' : ''}" style="${todayStyle}">${d}</span>`;
    }
    const actions = [
      { actionId: 'calendar.prev_month', label: '上月' },
      { actionId: 'calendar.today', label: '今日' },
      { actionId: 'calendar.next_month', label: '下月' },
    ];
    return {
      actions,
      html: `<div class="wc wc-cal-grid-wrap"><div class="wc-cal-header"><span class="wc-label-strong">${year} 年 ${month} 月</span><div class="wc-cal-nav"><button type="button" class="wc-act-btn" data-action="calendar.prev_month" aria-label="上月">${icons.renderIconSvg('chevron_left', { size: 13 })}</button><button type="button" class="wc-act-btn wc-act-text" data-action="calendar.today">今</button><button type="button" class="wc-act-btn" data-action="calendar.next_month" aria-label="下月">${icons.renderIconSvg('chevron_right', { size: 13 })}</button></div></div><div class="wc-cal-weekdays">${['一', '二', '三', '四', '五', '六', '日'].map((w) => `<span>${w}</span>`).join('')}</div><div class="wc-cal-days">${cells}</div></div>`,
    };
  }

  function renderWeather(card, state, theme) {
    const w = state.weather;
    const sz = card.sizeClass;
    const mono = theme.chartMode === 'monochrome_ink';
    const weatherIcon = icons.renderIconSvg(w.icon, {
      size: sz === 'small' ? 30 : 38,
      strokeWidth: 1.5,
      color: mono ? theme.inkCss : theme.accentPalette.primary,
    });
    // 日出日落太阳轨迹弧线（无霓虹渐变胶囊）
    const sunX = (14 + w.solarProgress * 132).toFixed(1);
    const sunY = (28 - Math.sin(w.solarProgress * Math.PI) * 20).toFixed(1);
    const arcColor = mono ? theme.inkCss : theme.accentPalette.warn;
    const solarArc = `<svg class="wc-solar-arc" width="160" height="32" viewBox="0 0 160 32" aria-hidden="true"><path d="M 14 28 Q 80 -10 146 28" fill="none" stroke="${theme.hairlineRgba}" stroke-width="1.2" stroke-dasharray="3 3"/><circle cx="${sunX}" cy="${sunY}" r="3.6" fill="${arcColor}"/></svg>`;

    if (sz === 'small') {
      return `<div class="wc wc-weather-sm"><div class="wc-weather-sm-top"><span class="wc-sub">${esc(w.city)}</span>${weatherIcon}</div><div class="wc-weather-temp wc-font-tabular">${w.tempC}°</div><div class="wc-sub">${esc(w.condition)} · 湿度 ${w.humidity}%</div></div>`;
    }

    return `<div class="wc wc-weather-md wc-sz-${sz}"><div class="wc-weather-main"><div><div class="wc-sub">${esc(w.city)} · 更新于 ${esc(w.updatedAt)}</div><div class="wc-weather-temp-lg wc-font-tabular">${w.tempC}°</div><div class="wc-sub">${esc(w.condition)} · 体感 ${w.feelsLikeC}°</div></div><div class="wc-weather-art">${weatherIcon}</div></div><div class="wc-weather-foot" style="border-top-color:${theme.hairlineRgba}"><div class="wc-weather-pills"><span>${icons.renderIconSvg('droplet', { size: 12, color: theme.mutedCss })} ${w.humidity}%</span><span>${icons.renderIconSvg('wind', { size: 12, color: theme.mutedCss })} ${w.windKmh} km/h</span></div><div class="wc-weather-solar"><span class="wc-mono-xs">${w.sunrise}</span>${solarArc}<span class="wc-mono-xs">${w.sunset}</span></div></div></div>`;
  }

  function renderDevices(card, state, theme) {
    const sz = card.sizeClass;
    const list = state.devices.slice(0, sz === 'small' ? 2 : 3);
    const rows = list
      .map((d) => {
        const barColor =
          d.pct <= 25 ? theme.accentPalette.warn : d.pct <= 65 ? theme.accentPalette.secondary : theme.accentPalette.ok;
        const chargeIcon = d.charging
          ? icons.renderIconSvg('bolt', { size: 11, color: barColor })
          : '';
        return `<div class="wc-dev-row"><div class="wc-dev-head"><span class="wc-dev-name">${icons.renderIconSvg(d.kind, { size: 14, color: theme.mutedCss })}<span>${esc(d.name)}</span></span><span class="wc-dev-pct wc-font-tabular">${chargeIcon}${d.pct}%</span></div><div class="wc-track-rail" style="background:${theme.hairlineRgba}"><div class="wc-track-fill" style="width:${d.pct}%;background:${barColor}"></div></div></div>`;
      })
      .join('');
    return `<div class="wc wc-devices wc-sz-${sz}">${rows}</div>`;
  }

  function renderTodos(card, state, theme) {
    const sz = card.sizeClass;
    const visible = state.todos
      .filter((t) => (!card.hideDone ? true : !t.done))
      .slice(0, sz === 'square' ? 6 : 3);
    const openCount = state.todos.filter((t) => !t.done).length;
    const actions = [{ actionId: 'todo.toggle_hide_done', label: card.hideDone ? '显示已完成' : '隐藏已完成' }];
    const rows = visible
      .map((t) => {
        actions.push({ actionId: `todo.toggle:${t.id}`, label: t.text });
        const checkSvg = t.done
          ? icons.renderIconSvg('check', { size: 12, color: theme.accentPalette.ok, strokeWidth: 2.2 })
          : icons.renderIconSvg('circle', { size: 12, color: theme.mutedCss });
        return `<button type="button" class="wc-todo-row${t.done ? ' is-done' : ''}" data-action="todo.toggle:${esc(t.id)}" style="background:${theme.subSurfaceBg};border-color:${theme.subSurfaceBorder}"><span class="wc-todo-ico">${checkSvg}</span><span class="wc-todo-text">${esc(t.text)}</span></button>`;
      })
      .join('');
    return {
      actions,
      html: `<div class="wc wc-todos wc-sz-${sz}"><div class="wc-todo-head"><span class="wc-label-strong">待办 · ${openCount} 项</span><button type="button" class="wc-act-btn wc-act-text" data-action="todo.toggle_hide_done">${icons.renderIconSvg('eye_off', { size: 12 })}<span>${card.hideDone ? '全部' : '隐藏已完成'}</span></button></div><div class="wc-todo-list">${rows}</div></div>`,
    };
  }

  function renderCompanion(card, state, theme) {
    const c = state.companion;
    const sz = card.sizeClass;
    const robotSvg = `<svg width="26" height="20" viewBox="0 0 26 20" aria-hidden="true"><circle cx="8" cy="8" r="2.3" fill="${theme.inkCss}"/><circle cx="18" cy="8" r="2.3" fill="${theme.inkCss}"/><rect x="9.5" y="13.5" width="7" height="2.4" rx="1.2" fill="${theme.accentPalette.primary}"/></svg>`;
    const actions = [{ actionId: 'companion.open_chat', label: '继续对话' }];
    return {
      actions,
      html: `<div class="wc wc-companion wc-sz-${sz}"><div class="wc-comp-head"><div class="wc-comp-id">${robotSvg}<span class="wc-label-strong">${esc(c.persona)}</span></div><span class="wc-comp-pill" style="background:${theme.subSurfaceBg};color:${theme.accentPalette.primary}">${esc(c.status)}</span></div><p class="wc-comp-msg">${esc(c.message)}</p><button type="button" class="wc-comp-cta" data-action="companion.open_chat" style="border-top-color:${theme.hairlineRgba}">${icons.renderIconSvg('chat', { size: 13, color: theme.accentPalette.primary })}<span>继续对话</span></button></div>`,
    };
  }

  function renderWidgetCard(cardIndex, state, surfaceTheme, opts = {}) {
    const card = state.cards[cardIndex];
    const now = opts.now || new Date();
    const sizeSpec = presets.SIZE_CLASSES[card.sizeClass] || presets.SIZE_CLASSES.medium;
    let html = '';
    let actions = [];

    switch (cardIndex) {
      case 0:
        html = renderClock(card, surfaceTheme, now);
        break;
      case 1: {
        const res = renderMusic(card, state, surfaceTheme);
        html = res.html;
        actions = res.actions;
        break;
      }
      case 2:
        html = renderHardware(card, state, surfaceTheme);
        break;
      case 3:
        html = renderCountdown(card, state, surfaceTheme);
        break;
      case 4: {
        const res = renderCalendar(card, state, surfaceTheme, now);
        html = res.html;
        actions = res.actions;
        break;
      }
      case 5:
        html = renderWeather(card, state, surfaceTheme);
        break;
      case 6:
        html = renderDevices(card, state, surfaceTheme);
        break;
      case 7: {
        const res = renderTodos(card, state, surfaceTheme);
        html = res.html;
        actions = res.actions;
        break;
      }
      case 8:
      default: {
        const res = renderCompanion(card, state, surfaceTheme);
        html = res.html;
        actions = res.actions;
        break;
      }
    }

    return {
      html,
      actions,
      width: sizeSpec.w,
      height: sizeSpec.h,
    };
  }

  function canInteractWithCard(card, hitKind) {
    if (hitKind === 'action' || hitKind === 'capsule') return true;
    return !card.locked;
  }

  function dispatchWidgetAction(state, cardIndex, actionId) {
    const next = JSON.parse(JSON.stringify(state));
    if (actionId === 'music.toggle') {
      next.media.playing = !next.media.playing;
      return next;
    }
    if (actionId === 'music.next') {
      next.media.trackIndex = (next.media.trackIndex + 1) % next.media.tracks.length;
      return next;
    }
    if (actionId === 'music.prev') {
      next.media.trackIndex =
        (next.media.trackIndex - 1 + next.media.tracks.length) % next.media.tracks.length;
      return next;
    }
    if (actionId === 'calendar.prev_month') {
      next.calendarMonthOffset = (next.calendarMonthOffset || 0) - 1;
      return next;
    }
    if (actionId === 'calendar.next_month') {
      next.calendarMonthOffset = (next.calendarMonthOffset || 0) + 1;
      return next;
    }
    if (actionId === 'calendar.today') {
      next.calendarMonthOffset = 0;
      return next;
    }
    if (actionId === 'todo.toggle_hide_done') {
      next.cards[7].hideDone = !next.cards[7].hideDone;
      return next;
    }
    if (actionId.startsWith('todo.toggle:')) {
      const id = actionId.slice('todo.toggle:'.length);
      const item = next.todos.find((t) => t.id === id);
      if (item) item.done = !item.done;
      return next;
    }
    if (actionId === 'companion.open_chat') {
      next.companion.lastAction = '已唤起紧凑对话窗';
      return next;
    }
    return next;
  }

  return {
    WIDGET_META,
    renderWidgetCard,
    dispatchWidgetAction,
    canInteractWithCard,
  };
});
