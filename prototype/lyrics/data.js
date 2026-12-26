(() => {
  'use strict';

  const TRACKS = [
    {
      id: 'starlight',
      title: '星轨微光',
      artist: 'Lumi Ensemble',
      album: 'Orbital Whisper',
      seal: '星轨',
      duration: 52,
      artGradient: 'linear-gradient(135deg, #6366f1 0%, #0ea5e9 100%)',
      glowColors: ['#6366f1', '#0ea5e9'],
      accent: '#818cf8',
      lines: [
        { t: 0.0,  main: '夜色轻轻落进窗前的玻璃', sub: 'Nightfall drifts softly across the window glass', longWords: ['轻轻', '玻璃'] },
        { t: 4.2,  main: '未眠的像素闪烁着微弱呼吸', sub: 'Sleepless pixels breathe in a quiet glow', longWords: ['闪烁', '呼吸'] },
        { t: 8.6,  main: '我们把旋律折成透明的羽翼', sub: 'We fold the melody into translucent wings', bg: '（折成透明的羽翼）', longWords: ['羽翼'] },
        { t: 13.0, main: '在无声的桌面划过一道星轨', sub: 'Tracing a starlight trail across the silent screen', duet: true, longWords: ['星轨'] },
        { t: 17.5, type: 'interlude', main: '···', sub: '间奏 · Interlude' },
        { t: 22.0, main: '每一拍心跳都与光波共振', sub: 'Every heartbeat resonates with waves of light', longWords: ['共振'] },
        { t: 26.4, main: '穿过城市的雾，抵达最柔软的清晨', sub: 'Through the city mist, toward the gentlest dawn', longWords: ['柔软', '清晨'] },
        { t: 31.2, main: '不必追赶时间缓慢的脚步', sub: 'No need to chase the unhurried steps of time', longWords: ['缓慢'] },
        { t: 35.8, main: '此刻的微光恰好照亮眼底', sub: 'This faint shimmer lights up everything we need', duet: true, longWords: ['眼底'] },
        { t: 40.4, main: '让风停在指尖，让节奏归于宁静', sub: 'Let the breeze rest on fingertips, let rhythm settle', bg: '（归于宁静）', longWords: ['宁静'] },
        { t: 45.2, main: '直到下一束星光再次亮起', sub: 'Until the next beam of starlight awakens again', longWords: ['亮起'] }
      ]
    },
    {
      id: 'horizon',
      title: 'Midnight Horizon',
      artist: 'Aether & K',
      album: 'Velvet Skyline',
      seal: '午夜',
      duration: 52,
      artGradient: 'linear-gradient(135deg, #f43f5e 0%, #fb923c 100%)',
      glowColors: ['#f43f5e', '#fb923c'],
      accent: '#fb7185',
      lines: [
        { t: 0.0,  main: 'Drifting past the edge of midnight', sub: '越过午夜的边缘缓缓漂流', longWords: ['midnight'] },
        { t: 4.2,  main: 'Neon echoes melting into glass', sub: '霓虹回声融化在透明玻璃之中', longWords: ['glass'] },
        { t: 8.5,  main: 'Hold the silence between every chord', sub: '握住每个和弦之间短暂的留白', bg: '(between every chord)', longWords: ['silence'] },
        { t: 13.0, main: 'Watch the aurora rise above the noise', sub: '看极光在喧嚣之上悄然升起', duet: true, longWords: ['aurora'] },
        { t: 17.5, type: 'interlude', main: '···', sub: 'Instrumental Break' },
        { t: 22.0, main: 'Weightless shadows dancing on the air', sub: '失重的剪影在空气里轻盈起舞', longWords: ['dancing'] },
        { t: 26.6, main: 'Every frequency remembers your name', sub: '每一段频率都记得你的名字', longWords: ['name'] },
        { t: 31.2, main: 'Slow down the orbit, breathe in the glow', sub: '放慢星轨的速度，呼吸这片微光', longWords: ['glow'] },
        { t: 35.8, main: 'We are the quiet spark before the dawn', sub: '我们是黎明前最安静的那点星火', duet: true, longWords: ['dawn'] },
        { t: 40.4, main: 'Let the skyline fade to velvet blue', sub: '让天际线渐隐成深邃的丝绒蓝', bg: '(velvet blue)', longWords: ['blue'] },
        { t: 45.2, main: 'Stay right here on the midnight horizon', sub: '就停留在这片午夜地平线之上', longWords: ['horizon'] }
      ]
    },
    {
      id: 'zankyou',
      title: '夜明けの残響',
      artist: 'Tsukimiya',
      album: 'Glass Morning',
      seal: '黎明',
      duration: 52,
      artGradient: 'linear-gradient(135deg, #8b5cf6 0%, #14b8a6 100%)',
      glowColors: ['#8b5cf6', '#14b8a6'],
      accent: '#2dd4bf',
      lines: [
        { t: 0.0,  main: '静かな朝に光がほどけて', sub: '光芒在安静的清晨缓缓散开', longWords: ['ほどけて'] },
        { t: 4.3,  main: '窓辺の空気が淡く揺れてる', sub: '窗边的空气轻轻泛起微光涟漪', longWords: ['揺れてる'] },
        { t: 8.8,  main: '遠い旋律を指先でなぞれば', sub: '用指尖轻轻描摹遥远的旋律', bg: '（指先でなぞれば）', longWords: ['旋律'] },
        { t: 13.2, main: '昨日のノイズは風へと溶けた', sub: '昨日的喧嚣早已融化在风中', duet: true, longWords: ['溶けた'] },
        { t: 17.6, type: 'interlude', main: '···', sub: '間奏 · Interlude' },
        { t: 22.2, main: '透明な声が胸に響き渡る', sub: '透明的歌声在心底悄然回响', longWords: ['響き渡る'] },
        { t: 26.8, main: 'まだ誰も知らない街の鼓動', sub: '尚无人知晓的清晨城市心跳', longWords: ['鼓動'] },
        { t: 31.4, main: '青い夜明けと交わる一瞬', sub: '与蔚蓝黎明交汇的那一瞬间', longWords: ['一瞬'] },
        { t: 36.0, main: '残響だけが空を漂い続け', sub: '唯有余音仍在天际轻轻飘荡', duet: true, longWords: ['残響'] },
        { t: 40.6, main: '目を閉じればまた光に会える', sub: '闭上眼睛便能再次遇见微光', bg: '（光に会える）', longWords: ['会える'] },
        { t: 45.4, main: '新しい朝が静かに始まった', sub: '全新的清晨已悄然拉开序幕', longWords: ['始まった'] }
      ]
    }
  ];

  const STYLES = [
    {
      id: 'dual',
      name: '经典双行交错',
      short: '双行交错',
      badge: 'KTV',
      group: 'core',
      desc: '左右交替的双行歌词排版，当前行扫色高亮 + 下句柔切预览。',
      bar:    { standard: [620, 108], half: [560, 108] },
      bg:     { standard: [720, 132], half: [640, 132] },
      widget: { card: [460, 210], split: [600, 240], vinyl: [580, 248], borderless: [460, 190] }
    },
    {
      id: 'focus',
      name: '极简聚焦',
      short: '极简聚焦',
      badge: '双语',
      group: 'core',
      desc: '大字号单主行 + 双语译文；无译文时自动兜底展示下一句预览。',
      bar:    { standard: [580, 102], half: [520, 102] },
      bg:     { standard: [700, 132], half: [620, 132] },
      widget: { card: [440, 204], split: [580, 232], vinyl: [560, 244], borderless: [440, 186] }
    },
    {
      id: 'fluid',
      name: '流体滚动',
      short: '流体滚动',
      badge: 'AMLL',
      group: 'core',
      desc: 'Apple Music / AMLL 错峰弹簧物理、景深模糊、悬停去模糊可点选跳转。',
      bar:    { standard: [520, 290], half: [560, 320] },
      bg:     { standard: [680, 380], half: [620, 360] },
      widget: { card: [440, 300], split: [600, 290], vinyl: [580, 292], borderless: [440, 286] }
    },
    {
      id: 'kinetic',
      name: '动感逐词弹跳',
      short: '逐词弹跳',
      badge: '新颖',
      group: 'creative',
      desc: 'Spotify / 动态排印风，逐词弹性放大入场，长音词带柔光上浮。',
      bar:    { standard: [600, 152], half: [540, 152] },
      bg:     { standard: [720, 206], half: [640, 196] },
      widget: { card: [460, 240], split: [600, 260], vinyl: [580, 264], borderless: [460, 224] }
    },
    {
      id: 'editorial',
      name: '杂志竖排诗笺',
      short: '竖排诗笺',
      badge: '东方',
      group: 'creative',
      desc: '竖排留白排印，自上而下（180°）扫色，贴靠侧边不挡屏幕中央工作区。',
      bar:    { standard: [210, 420], half: [220, 440] },
      bg:     { standard: [238, 468], half: [238, 468] },
      widget: { card: [244, 420], split: [420, 420], vinyl: [440, 410], borderless: [220, 408] }
    },
    {
      id: 'vinyl_ribbon',
      name: '黑胶音轨胶囊',
      short: '音轨胶囊',
      badge: '硬件感',
      group: 'creative',
      desc: '横向流光胶囊：旋转迷你黑胶 + 脉冲环 + 居中歌词 + 环形进度与播控。',
      bar:    { standard: [610, 78], half: [560, 78] },
      bg:     { standard: [660, 88], half: [600, 88] },
      widget: { card: [490, 128], split: [620, 178], vinyl: [600, 196], borderless: [490, 118] }
    },
    {
      id: 'cinema',
      name: '电影字幕遮幅',
      short: '电影字幕',
      badge: '剧场',
      group: 'creative',
      desc: '宽银幕剧场字距 + 柔和双语字幕 + 底部极细专辑色呼吸进度光带。',
      bar:    { standard: [700, 96], half: [620, 96] },
      bg:     { standard: [780, 118], half: [680, 114] },
      widget: { card: [500, 196], split: [620, 224], vinyl: [600, 232], borderless: [500, 178] }
    }
  ];

  const WALLPAPERS = [
    { id: 'starlight', name: '深空极光', theme: 'dark' },
    { id: 'midnight',  name: '暗夜蓝调', theme: 'dark' },
    { id: 'twilight',  name: '暖调落日', theme: 'dark' },
    { id: 'mist',      name: '晨雾浅色', theme: 'light' }
  ];

  const WIDGET_LAYOUTS = [
    { id: 'card',       name: '流体方卡' },
    { id: 'split',      name: '专辑双栏' },
    { id: 'vinyl',      name: '黑胶唱片' },
    { id: 'borderless', name: '极简无界' }
  ];

  const WIDGET_SURFACES = [
    { id: 'glass',      name: '毛玻璃' },
    { id: 'liquid',     name: '液态深玻' },
    { id: 'borderless', name: '无界' }
  ];

  window.LUMI_LYRICS_DATA = {
    TRACKS,
    STYLES,
    WALLPAPERS,
    WIDGET_LAYOUTS,
    WIDGET_SURFACES
  };
})();
