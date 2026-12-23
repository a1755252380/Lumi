use rand::{Rng, rngs::OsRng};

#[derive(Clone, Debug)]
pub struct TarotCard {
    pub id: String,
    pub is_major: bool,
    pub suit: &'static str,
    pub num: &'static str,
    pub cn: String,
    pub en: String,
    pub elem: &'static str,
    pub good: bool,
    pub wiki_url: String,
    pub st_url: String,
    pub up_kw: &'static str,
    pub rev_kw: &'static str,
    pub up_tip: &'static str,
    pub rev_tip: &'static str,
}

#[derive(Clone, Debug)]
pub struct DeckEntry {
    pub card: TarotCard,
    pub reversed: bool,
}

#[derive(Clone, Debug)]
pub struct DrawnSlot {
    #[allow(dead_code)]
    pub slot_index: usize,
    pub slot_label: &'static str,
    pub card: TarotCard,
    pub reversed: bool,
    pub flipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadKind {
    Single,
    Trinity,
    Choice,
}

impl SpreadKind {
    pub fn from_key(key: &str) -> Self {
        match key {
            "trinity" => Self::Trinity,
            "choice" => Self::Choice,
            _ => Self::Single,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Trinity => "trinity",
            Self::Choice => "choice",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Single => "单牌 · 每日指引",
            Self::Trinity => "圣三角 · 时序脉络",
            Self::Choice => "二选一 · 岔路抉择",
        }
    }

    pub fn count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Trinity => 3,
            Self::Choice => 5,
        }
    }

    pub fn recs(self) -> &'static [&'static str] {
        match self {
            Self::Single => &[
                "今天的能量关键词是什么？",
                "此刻我最需要留意什么？",
                "给我一个当下的直觉指引",
            ],
            Self::Trinity => &[
                "这段关系的过去与走向",
                "当前项目的发展脉络",
                "这件事接下来的演变趋势",
            ],
            Self::Choice => &[
                "留任现职还是接受新机会？",
                "主动推进还是先观望等待？",
                "选择方案 A 还是方案 B？",
            ],
        }
    }

    pub fn slot_labels(self) -> &'static [&'static str] {
        match self {
            Self::Single => &["今日指引"],
            Self::Trinity => &["过去", "现在", "未来"],
            Self::Choice => &[
                "核心现状",
                "选项 A · 过程",
                "选项 A · 结果",
                "选项 B · 过程",
                "选项 B · 结果",
            ],
        }
    }
}

type MajorRow = (
    &'static str, &'static str, &'static str, &'static str, bool,
    &'static str, &'static str, &'static str, &'static str, &'static str, &'static str,
);

const MAJOR_RAW: &[MajorRow] = &[
    ("0", "愚者", "The Fool", "风", true, "RWS_Tarot_00_Fool.jpg", "ar00", "新起点 · 信任直觉 · 无畏自由", "鲁莽 · 犹豫不前 · 忽视风险", "保持轻盈与好奇，顺着直觉勇敢迈出第一步。", "先看清脚下细节与边界，再决定步伐。"),
    ("I", "魔术师", "The Magician", "风", true, "RWS_Tarot_01_Magician.jpg", "ar01", "行动力 · 显化创造 · 资源齐备", "精力分散 · 缺乏落地 · 自我怀疑", "所需条件已齐备，此刻适合主动把想法变成现实。", "收拢分散的注意力，先专注落定一件事。"),
    ("II", "女祭司", "The High Priestess", "水", false, "RWS_Tarot_02_High_Priestess.jpg", "ar02", "直觉洞察 · 静观其变 · 潜意识", "信息遮蔽 · 忽略内心 · 思绪焦躁", "答案藏在安静的直觉深处，不必急于对外表态。", "暂时远离外界杂音，给自己留一段独处沉淀。"),
    ("III", "皇后", "The Empress", "土", true, "RWS_Tarot_03_Empress.jpg", "ar03", "丰盛滋养 · 创造力 · 温柔生长", "过度付出 · 停滞感 · 忽略自我", "用温和与耐心滋养当下，美好的成果正自然成熟。", "先把精力收回来照顾自己，再顾及他人的期待。"),
    ("IV", "皇帝", "The Emperor", "火", false, "RWS_Tarot_04_Emperor.jpg", "ar04", "秩序掌控 · 稳固根基 · 果断边界", "过度固执 · 控制欲强 · 缺乏弹性", "建立清晰的规则与执行计划，稳扎稳打最见成效。", "适当放松紧绷的控制欲，给变化留出一点弹性。"),
    ("V", "教皇", "The Hierophant", "土", false, "RWS_Tarot_05_Hierophant.jpg", "ar05", "成熟经验 · 导师指引 · 稳妥传承", "打破常规 · 独立思考 · 摆脱束缚", "借鉴成熟的方法或请教前辈，能帮你少走弯路。", "不必盲从既有框架，大胆走出属于自己的节奏。"),
    ("VI", "恋人", "The Lovers", "风", true, "RWS_Tarot_06_Lovers.jpg", "ar06", "真诚契合 · 内心抉择 · 价值共鸣", "立场分歧 · 摇摆不定 · 价值冲突", "忠于内心真正认同的价值，做出坦诚而笃定的选择。", "先厘清自己最在乎的底线，再谈妥协与沟通。"),
    ("VII", "战车", "The Chariot", "水", true, "RWS_Tarot_07_Chariot.jpg", "ar07", "意志突破 · 掌控方向 · 势如破竹", "方向偏离 · 情绪急躁 · 失去节奏", "目标既已清晰，集中意志果断推进，终将破局。", "先校准方向再踩油门，避免被焦躁带偏节奏。"),
    ("VIII", "力量", "Strength", "火", true, "RWS_Tarot_08_Strength.jpg", "ar08", "以柔克刚 · 内在笃定 · 温柔勇气", "能量疲惫 · 自我消耗 · 信心不足", "用温和而坚定的耐心去化解阻力，远胜硬碰硬。", "允许自己暂时放慢喘息，恢复元气比硬撑重要。"),
    ("IX", "隐者", "The Hermit", "土", false, "RWS_Tarot_09_Hermit.jpg", "ar09", "向内沉淀 · 独立思考 · 提灯寻路", "过度孤立 · 逃避现实 · 封闭内心", "放慢外部喧嚣，向内梳理会让你看清真正方向。", "别把所有重担都闷在心里，适度向外界敞开。"),
    ("X", "命运之轮", "Wheel of Fortune", "火", true, "RWS_Tarot_10_Wheel_of_Fortune.jpg", "ar10", "转机降临 · 周期更迭 · 顺势而为", "暂时阻力 · 节奏延迟 · 抗拒变化", "顺应正在展开的转折窗口，借势而行会事半功倍。", "低谷只是周期的过渡，稳住心态静待轮盘回转。"),
    ("XI", "正义", "Justice", "风", false, "RWS_Tarot_11_Justice.jpg", "ar11", "客观公正 · 清晰权衡 · 因果明朗", "天平失衡 · 情绪偏见 · 回避责任", "回归事实与理性权衡，公正的答案自会浮现。", "检视是否有被情绪遮蔽的盲区，重新校准判断。"),
    ("XII", "倒吊人", "The Hanged Man", "水", false, "RWS_Tarot_12_Hanged_Man.jpg", "ar12", "换位顿悟 · 主动暂停 · 破局视角", "无谓僵持 · 拖延消耗 · 执念不放", "换个颠倒的视角审视现状，暂时的停顿正是在蓄力。", "若旧路已明显走不通，果断松手跳出僵局。"),
    ("XIII", "死神", "Death", "水", false, "RWS_Tarot_13_Death.jpg", "ar13", "深刻蜕变 · 告别旧局 · 迎来新生", "恋旧不舍 · 抗拒结束 · 迟滞停摆", "干净利落地告别已耗尽的旧阶段，新秩序才会腾出空间。", "放下对过往惯性的执着，真正的蜕变就在眼前。"),
    ("XIV", "节制", "Temperance", "火", true, "RWS_Tarot_14_Temperance.jpg", "ar14", "平衡融合 · 循序渐进 · 内心疗愈", "节奏失调 · 急于求成 · 情绪极端", "不疾不徐地调和各方节奏，平稳推进就是最快。", "收敛极端念头，先恢复日常作息与内在平衡。"),
    ("XV", "恶魔", "The Devil", "土", false, "RWS_Tarot_15_Devil.jpg", "ar15", "觉察执念 · 欲望诱惑 · 看清束缚", "挣脱松绑 · 清醒自救 · 重获自由", "看清是什么焦虑或欲望在牵动你，觉察本身就是松绑。", "你正在摆脱消耗性的旧惯性，继续保持清醒。"),
    ("XVI", "高塔", "The Tower", "火", false, "RWS_Tarot_16_Tower.jpg", "ar16", "打破假象 · 突发顿悟 · 推倒重建", "内在震荡 · 延迟变动 · 主动缓冲", "旧框架的松动是为了让你重建更真实稳固的未来。", "主动做小步修正，远胜被动等待剧烈变化。"),
    ("XVII", "星星", "The Star", "风", true, "RWS_Tarot_17_Star.jpg", "ar17", "澄明希望 · 深度疗愈 · 灵感涌现", "信心动摇 · 暂时疲惫 · 自我设限", "前路正变得清澈明朗，保持信任与温柔的期待。", "别因一时低迷否定自己，指引你的微光一直都在。"),
    ("XVIII", "月亮", "The Moon", "水", false, "RWS_Tarot_18_Moon.jpg", "ar18", "迷雾敏锐 · 潜意识浮现 · 审慎核实", "迷雾渐散 · 真相浮现 · 情绪释怀", "局面仍有隐匿信息，先耐心观察核实再做判断。", "笼罩的困惑正在消退，真实情况很快水落石出。"),
    ("XIX", "太阳", "The Sun", "火", true, "RWS_Tarot_19_Sun.jpg", "ar19", "明朗喜悦 · 坦荡成功 · 温暖收获", "短暂云翳 · 过度乐观 · 延迟兑现", "局势温暖而清晰，大方展现自己并享受应得的成果。", "好消息只是稍微晚一点，保持踏实即可顺利兑现。"),
    ("XX", "审判", "Judgement", "火", true, "RWS_Tarot_20_Judgement.jpg", "ar20", "清醒觉醒 · 复盘跃升 · 聆听召唤", "自我苛责 · 犹豫迟疑 · 错失信号", "总结过往的回响，你已准备好迈向全新的阶段。", "不必反复苛责过去，接纳当下就能重新启航。"),
    ("XXI", "世界", "The World", "土", true, "RWS_Tarot_21_World.jpg", "ar21", "圆满达成 · 完整闭环 · 新周期开启", "临门一脚 · 收尾未完 · 延迟完结", "一段重要旅程迎来圆满收官，值得安心庆祝并展望新章。", "距离圆满只差最后一步，把收尾细节补齐即可。"),
];

type MinorRank = (
    &'static str, &'static str, bool,
    &'static str, &'static str, &'static str, &'static str,
);

struct SuitSpec {
    key: &'static str,
    cn: &'static str,
    en: &'static str,
    elem: &'static str,
    wiki_prefix: &'static str,
    st_prefix: &'static str,
    ranks: &'static [MinorRank],
}

const WANDS_RANKS: &[MinorRank] = &[
    ("王牌", "Ace", true, "灵感爆发 · 热情起航", "动力不足 · 延迟启动", "一股崭新的热情与创意正在萌芽，大胆点燃它。", "先厘清真正驱动你的目标，避免三分钟热度。"),
    ("二", "Two", true, "远景规划 · 格局初定", "畏惧未知 · 计划滞后", "你已手握筹码，是时候放眼更广阔的版图。", "别被眼前安逸困住，小步试探新方向。"),
    ("三", "Three", true, "初见成效 · 拓展延伸", "进度放缓 · 预期偏差", "前期的布局开始回响，保持耐心迎接更远的收获。", "复盘协作环节，及时调整航线即可。"),
    ("四", "Four", true, "阶段欢庆 · 稳固归属", "短暂波动 · 氛围微紧", "值得为当下的稳定与阶段成果停留片刻庆祝。", "先安顿好内在与身边的小环境，再向外拓展。"),
    ("五", "Five", false, "良性竞争 · 观点碰撞", "回避冲突 · 内耗僵持", "不同声音的碰撞能激发出更好的方案，保持坦诚。", "分清哪些争执值得投入，远离无意义的消耗。"),
    ("六", "Six", true, "凯旋认可 · 自信闪耀", "短暂失落 · 过度在意评价", "你的努力正被看见，大方接纳这份肯定与掌声。", "不必依赖外界掌声定义价值，内在笃定更持久。"),
    ("七", "Seven", false, "坚定立场 · 迎难守成", "疲于应对 · 动摇退让", "守住你认定的核心原则，优势其实仍在你手中。", "挑最关键的阵地守住，不必事事硬扛。"),
    ("八", "Eight", true, "迅速推进 · 佳音将至", "节奏受阻 · 沟通延迟", "事情正进入加速通道，顺势而为、果断回应。", "放慢半拍核对细节，避免仓促出错。"),
    ("九", "Nine", false, "韧性坚守 · 临近终点", "身心倦怠 · 过度防备", "虽有疲惫但已走过最难的路，再坚持最后一段。", "允许自己卸下一点防备，适度求助与休整。"),
    ("十", "Ten", false, "重任在肩 · 负重前行", "学会放手 · 减负松绑", "你揽下了太多责任，是时候拆分任务、量力而行。", "把不属于自己的包袱放下，轻装反而走得更远。"),
    ("侍从", "Page", true, "好奇探索 · 跃跃欲试", "缺乏定力 · 方向未明", "带着新手般的锐气去尝试，好消息或新灵感就在路上。", "把零散的想法收敛成一件可执行的小事。"),
    ("骑士", "Knight", true, "果敢冲锋 · 热情洋溢", "冲动急躁 · 缺乏耐性", "行动力拉满的时刻，敢想敢干能迅速打开局面。", "热血之余留三分冷静，避免因急躁忽略细节。"),
    ("王后", "Queen", true, "明朗魅力 · 独立自信", "情绪敏感 · 自我设限", "散发你的热情与笃定，自信就是最好的磁场。", "把关注点拉回自身光芒，不必被他人情绪左右。"),
    ("国王", "King", true, "远见卓识 · 统领全局", "急于主导 · 缺乏包容", "以清晰愿景与果断魄力引领局势，大局可期。", "倾听团队与身边人的声音，刚柔并济更稳妥。"),
];

const CUPS_RANKS: &[MinorRank] = &[
    ("王牌", "Ace", true, "丰沛情感 · 心灵滋养", "情绪封闭 · 压抑感受", "一颗真诚温柔的心正被点亮，敞开迎接善意与灵感。", "允许自己真实感受情绪，不必强装无所谓。"),
    ("二", "Two", true, "双向奔赴 · 默契契合", "沟通错频 · 心结微起", "彼此尊重与共鸣的良性关系正在建立，珍惜这份默契。", "主动迈出半步坦诚对话，误会很快就能化解。"),
    ("三", "Three", true, "欢聚共鸣 · 友情支持", "社交疲惫 · 过度迎合", "与同频伙伴分享喜悦，轻松的氛围会带来好运。", "给自己留出独处充电的空间，不必勉强合群。"),
    ("四", "Four", false, "向内沉思 · 审美疲劳", "重新觉醒 · 看见新机", "暂时的倦怠是提醒你重新审视真正渴望的东西。", "抬头看看身边递来的新机会，别只盯着过去。"),
    ("五", "Five", false, "短暂失落 · 疗愈遗憾", "走出阴霾 · 接纳前行", "允许自己为失去难过片刻，但别忘了身后仍有希望。", "遗憾正在翻篇，把目光转向依然丰盈的部分。"),
    ("六", "Six", true, "温暖回忆 · 纯真善意", "沉溺过往 · 难舍旧习", "重温初心或旧日善意，会给你带来温柔的力量。", "带着过往的美好往前走，而不必停留在原地。"),
    ("七", "Seven", false, "梦境纷呈 · 选项繁多", "看清现实 · 聚焦取舍", "眼花缭乱的想象里，选出最贴近现实的一两项落地。", "迷雾正在散去，你已能分辨哪些才是真正值得的。"),
    ("八", "Eight", false, "主动告别 · 追寻更深意义", "犹豫留恋 · 害怕改变", "当旧环境已无法滋养你，转身去寻找更高的风景。", "不必急着立刻抽身，先在心里做好告别准备。"),
    ("九", "Nine", true, "心满意足 · 愿望成真", "过度满足 · 忽略深层需求", "当下正迎来一段惬意顺遂的时光，安心享受这份丰盛。", "外在顺遂之外，也问问内心真正渴望的成长。"),
    ("十", "Ten", true, "圆满和谐 · 情感归属", "细微摩擦 · 期望落差", "温暖安定与长久陪伴的能量环绕着你，珍惜眼前人。", "用温柔的沟通修补日常小缝隙，和谐自会回归。"),
    ("侍从", "Page", true, "细腻直觉 · 温柔讯息", "情绪起伏 · 逃避现实", "留意脑海闪过的灵光与温柔讯息，直觉会指引你。", "稳住敏感的情绪，把感受转化为温和的表达。"),
    ("骑士", "Knight", true, "浪漫热忱 · 理想奔赴", "不切实际 · 情绪化波动", "带着赤诚与美感去推进心之所向，容易打动人心。", "浪漫的同时守住承诺与现实节奏，会走得更远。"),
    ("王后", "Queen", true, "共情疗愈 · 温润笃定", "过度共情 · 情绪透支", "你的温柔与洞察力极具疗愈感，信任自己的感受。", "照顾他人情绪的同时，记得先守好自己的边界。"),
    ("国王", "King", true, "情绪成熟 · 宽厚稳重", "压抑隐忍 · 难以敞开", "以平和包容的心态面对波澜，成熟的气度最令人安心。", "不必把所有情绪独自消化，适度倾诉也是力量。"),
];

const SWORDS_RANKS: &[MinorRank] = &[
    ("王牌", "Ace", true, "思维破晓 · 真相清晰", "思绪混乱 · 犹豫难决", "一阵清澈的理性之风吹散迷雾，适合做出明快决断。", "先理清核心事实，不必在信息不全时急着下结论。"),
    ("二", "Two", false, "权衡僵持 · 闭目回避", "打破僵局 · 面对选择", "暂时的回避换不来安心，摘下眼罩直面选项更轻松。", "你已经看清利弊，顺着理性与直觉迈出选择吧。"),
    ("三", "Three", false, "直面痛点 · 清醒疗愈", "释怀和解 · 伤痛渐愈", "坦然承认在意与失落，看清痛点正是疗愈的开始。", "阴雨正在过去，温柔地原谅自己与过往吧。"),
    ("四", "Four", true, "静谧休整 · 恢复心神", "疲惫硬撑 · 思绪难停", "此刻最明智的行动是暂停与休息，养足精神再出发。", "别让焦虑透支精力，强制给自己留一段安静时光。"),
    ("五", "Five", false, "权衡得失 · 避免无谓争胜", "放下执拗 · 寻求和解", "赢了争论却耗损关系并不划算，退一步海阔天空。", "选择体面收场与自我保护，比纠缠对错更重要。"),
    ("六", "Six", true, "渡过低谷 · 平稳过渡", "牵挂旧事 · 过渡略慢", "最颠簸的水域已经过去，你正驶向更平静的彼岸。", "允许过渡期慢一点，每一次前行都在远离消耗。"),
    ("七", "Seven", false, "巧思策略 · 独立行事", "坦诚面对 · 避免侥幸", "用更聪明灵活的方法绕开硬碰硬，同时留意细节。", "回归坦荡与透明，省去不必要的猜忌与负担。"),
    ("八", "Eight", false, "打破心牢 · 重拾主动", "松绑觉醒 · 看见出路", "束缚你的多半是脑中的担忧，其实你随时可以迈步。", "你正从自我设限中醒来，勇敢尝试新解法。"),
    ("九", "Nine", false, "过度焦虑 · 深夜思虑", "卸下重担 · 走出内耗", "许多担忧只存在于想象里，天亮后事情远没那么糟。", "把压在心头的思虑写下来或说出来，焦虑立刻减半。"),
    ("十", "Ten", false, "彻底终结 · 黎明将至", "触底反弹 · 重新振作", "最坏的阶段已经画上句点，接下来只会越来越亮。", "彻底告别消耗你的旧局，轻装迎接全新的黎明。"),
    ("侍从", "Page", true, "敏锐观察 · 思维活跃", "言辞过锐 · 信息繁杂", "保持警觉与好奇，敏锐的洞察会帮你抓住关键信息。", "核实消息来源，沟通时多留一分温和与分寸。"),
    ("骑士", "Knight", false, "雷厉风行 · 直击要害", "言行过急 · 缺乏缓冲", "果断出击能迅速撕开僵局，保持头脑清醒即可。", "冲刺前先看清周围人节奏，避免因太快留下疏漏。"),
    ("王后", "Queen", true, "独立清醒 · 边界分明", "过于苛刻 · 疏离防备", "用清晰理性的判断与坦诚表达，赢得真正的尊重。", "在坚持原则的同时保留一分柔软，沟通会更顺畅。"),
    ("国王", "King", true, "理性权威 · 客观决断", "冷峻固执 · 缺乏温度", "站在全局视角做客观决策，专业与公正将带来胜利。", "理性之外兼顾人情温度，方案会更容易落地。"),
];

const PENTACLES_RANKS: &[MinorRank] = &[
    ("王牌", "Ace", true, "务实新机 · 丰盛种子", "时机未熟 · 忽略细节", "一个扎实可见的好机会或资源正落入手中，稳稳接住。", "先打好基础与预算，机会很快会再次敲门。"),
    ("二", "Two", true, "灵活平衡 · 游刃有余", "事务繁杂 · 节奏吃紧", "在多项事务间保持弹性节奏，你能从容应对变化。", "给日程做做减法，先保住最核心的两件事。"),
    ("三", "Three", true, "匠心协作 · 专业认可", "沟通磨合 · 细节待修", "专注打磨专业细节并与伙伴协作，成果会非常扎实。", "对齐彼此分工与标准，能立刻提升推进效率。"),
    ("四", "Four", false, "稳健守成 · 安全感", "过度紧抓 · 错失流动", "守护已有成果是明智的，适当规划财务与精力边界。", "在安全范围内适度分享与投入，资源才会活起来。"),
    ("五", "Five", false, "短暂拮据 · 寻找支持", "走出低谷 · 迎来转机", "眼前的压力只是暂时的，别忘了身边始终有援助之手。", "局势正逐步回暖，务实调整节奏即可稳步回升。"),
    ("六", "Six", true, "公平互惠 · 善意流动", "付出失衡 · 边界模糊", "慷慨与回报正处于良性循环，互助会带来长久收益。", "看清关系中的付出与回报，保持健康对等。"),
    ("七", "Seven", true, "耐心耕耘 · 静待花开", "急于见效 · 怀疑投入", "之前的积累正在地下扎根，给成果多一点成熟时间。", "复盘投入产出比，微调方法而不是半途而废。"),
    ("八", "Eight", true, "专注精进 · 功不唐捐", "机械重复 · 缺乏灵感", "沉下心打磨手艺与日常功课，每一步都会化作底气。", "在重复中寻找优化空间，让努力更有巧劲。"),
    ("九", "Nine", true, "独立丰足 · 优雅自洽", "过度操劳 · 难享当下", "凭借自身实力赢得的从容与丰盛，值得好好犒赏自己。", "放慢脚步享受已有的成果，不必总紧绷着向前赶。"),
    ("十", "Ten", true, "长久基业 · 丰盈圆满", "短期波动 · 家族事务", "稳固而长远的丰盛正在沉淀，适合做长期主义规划。", "把眼光放长远，眼前的细小波动不影响整体根基。"),
    ("侍从", "Page", true, "踏实学习 · 务实起点", "拖延分心 · 缺乏落地", "保持谦逊与专注去学习新技能，这是极佳的起点。", "把宏大目标拆成今天就能完成的第一小步。"),
    ("骑士", "Knight", true, "稳步推进 · 可靠履约", "墨守成规 · 进度略慢", "虽不张扬但每一步都无比扎实，坚持下去必有收获。", "在稳健的基础上加一点灵活尝试，突破会更快到来。"),
    ("王后", "Queen", true, "温润丰饶 · 务实照料", "操心过度 · 忽略自我", "兼具务实能力与生活美感，把日子打理得井井有条。", "在照顾周遭之前，先给自己一份踏实的滋养。"),
    ("国王", "King", true, "丰盛掌控 · 沉稳可靠", "固执保守 · 过度看重物质", "以稳健眼光与丰富经验驾驭局面，丰硕回报水到渠成。", "在追求稳妥之外，也给生活留出一点轻盈与惊喜。"),
];

const SUITS: &[SuitSpec] = &[
    SuitSpec { key: "wands", cn: "权杖", en: "Wands", elem: "火", wiki_prefix: "Wands", st_prefix: "wa", ranks: WANDS_RANKS },
    SuitSpec { key: "cups", cn: "圣杯", en: "Cups", elem: "水", wiki_prefix: "Cups", st_prefix: "cu", ranks: CUPS_RANKS },
    SuitSpec { key: "swords", cn: "宝剑", en: "Swords", elem: "风", wiki_prefix: "Swords", st_prefix: "sw", ranks: SWORDS_RANKS },
    SuitSpec { key: "pentacles", cn: "星币", en: "Pentacles", elem: "土", wiki_prefix: "Pents", st_prefix: "pe", ranks: PENTACLES_RANKS },
];

const ST_RANK_CODES: &[&str] = &["ac", "02", "03", "04", "05", "06", "07", "08", "09", "10", "pa", "kn", "qu", "ki"];
const MINOR_NUMS: &[&str] = &["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "P", "Kn", "Q", "K"];

pub fn build_base_deck() -> Vec<TarotCard> {
    let mut deck = Vec::with_capacity(78);

    for (idx, m) in MAJOR_RAW.iter().enumerate() {
        deck.push(TarotCard {
            id: format!("major_{}", idx),
            is_major: true,
            suit: "major",
            num: m.0,
            cn: m.1.to_string(),
            en: m.2.to_string(),
            elem: m.3,
            good: m.4,
            wiki_url: format!("https://commons.wikimedia.org/wiki/Special:FilePath/{}?width=380", m.5),
            st_url: format!("https://www.sacred-texts.com/tarot/pkt/img/{}.jpg", m.6),
            up_kw: m.7,
            rev_kw: m.8,
            up_tip: m.9,
            rev_tip: m.10,
        });
    }

    for s in SUITS {
        for (idx, r) in s.ranks.iter().enumerate() {
            deck.push(TarotCard {
                id: format!("{}_{}", s.key, idx + 1),
                is_major: false,
                suit: s.key,
                num: MINOR_NUMS[idx],
                cn: format!("{}{}", s.cn, r.0),
                en: format!("{} of {}", r.1, s.en),
                elem: s.elem,
                good: r.2,
                wiki_url: format!(
                    "https://commons.wikimedia.org/wiki/Special:FilePath/{}{:02}.jpg?width=380",
                    s.wiki_prefix,
                    idx + 1
                ),
                st_url: format!(
                    "https://www.sacred-texts.com/tarot/pkt/img/{}{}.jpg",
                    s.st_prefix,
                    ST_RANK_CODES[idx]
                ),
                up_kw: r.3,
                rev_kw: r.4,
                up_tip: r.5,
                rev_tip: r.6,
            });
        }
    }

    deck
}

/// CSPRNG Fisher-Yates shuffle with traditional 50/50 reversed orientation locked at shuffle time.
pub fn create_shuffled_deck() -> Vec<DeckEntry> {
    let mut rng = OsRng;
    let mut entries: Vec<DeckEntry> = build_base_deck()
        .into_iter()
        .map(|card| DeckEntry {
            card,
            reversed: rng.gen_bool(0.5),
        })
        .collect();

    for i in (1..entries.len()).rev() {
        let j = rng.gen_range(0..=i);
        entries.swap(i, j);
    }

    entries
}

/// Performs a true physical cut on the locked 78-card array at index `k`.
pub fn physical_cut(deck: &mut Vec<DeckEntry>, k: usize) {
    if deck.is_empty() {
        return;
    }
    let idx = k.clamp(1, deck.len() - 1);
    deck.rotate_left(idx);
}

/// Builds the exact 1:1 offline AI synthesis text from lumi_1909_78.html.
pub fn build_offline_synthesis(question: &str, spread: SpreadKind, drawn: &[DrawnSlot]) -> String {
    let mut fire = 0usize;
    let mut water = 0usize;
    let mut air = 0usize;
    let mut earth = 0usize;
    let mut major_count = 0usize;
    let mut rev_count = 0usize;

    for d in drawn {
        match d.card.elem {
            "火" => fire += 1,
            "水" => water += 1,
            "风" => air += 1,
            _ => earth += 1,
        }
        if d.card.is_major {
            major_count += 1;
        }
        if d.reversed {
            rev_count += 1;
        }
    }

    let elems = [("火", fire), ("水", water), ("风", air), ("土", earth)];
    let dominant = elems.iter().max_by_key(|(_, c)| *c).map(|(e, _)| *e).unwrap_or("火");

    let elem_note = match dominant {
        "火" => "火元素占主导，象征行动力、热情与主动破局的窗口期。",
        "水" => "水元素占主导，提示你关注内在情绪流动、关系温度与直觉感应。",
        "风" => "风元素占主导，破局的关键在于清晰思考、坦诚沟通与果断取舍。",
        _ => "土元素占主导，务实落地、稳固根基与耐心积累将带来扎实回报。",
    };

    let total = drawn.len().max(1);
    let major_note = if major_count >= (total + 1) / 2 {
        format!(
            "本次牌阵中大阿卡纳占比达 {}/{}，说明此事触及较深层的阶段课题与重要转折。",
            major_count, total
        )
    } else {
        format!(
            "本次牌阵以小阿卡纳为主（大阿卡纳 {} 张），意味着局势更多由日常选择与具体行动塑造，主动权握在你手中。",
            major_count
        )
    };

    let mut lines = Vec::new();
    lines.push(format!("◆ 针对「{}」的 {} 深度推演：\n", question, spread.name()));

    for d in drawn {
        let orient = if d.reversed { "逆位" } else { "正位" };
        let tip = if d.reversed { d.card.rev_tip } else { d.card.up_tip };
        lines.push(format!("• {}（{} · {}）：{}", d.slot_label, d.card.cn, orient, tip));
    }

    lines.push(format!("\n◆ 牌阵结构：{}", major_note));
    lines.push(format!("◆ 元素脉络：{}", elem_note));

    if rev_count == 0 {
        lines.push("◆ 综合指引：全正位呈现顺畅明朗的能量流，信任此刻的直觉与节奏，稳步推进即可。".to_string());
    } else if rev_count == drawn.len() {
        lines.push("◆ 综合指引：逆位能量集中，提示当下更适合向内觉察与微调，先理顺内在节奏反而更省力。".to_string());
    } else {
        lines.push(format!(
            "◆ 综合指引：牌面呈 {} 正 {} 逆的平衡态，既有顺势推力也伴随温和提醒，推进时留好弹性空间。",
            drawn.len() - rev_count,
            rev_count
        ));
    }

    lines.join("\n")
}

/// Builds「星语」exclusive 1909 Rider-Waite-Smith Master Tarot Prompt for Lumi host `ai.stream` RPC.
pub fn build_host_ai_prompt(
    question: &str,
    spread: SpreadKind,
    lunar_name: &str,
    drawn: &[DrawnSlot],
) -> (String, String) {
    let system = concat!(
        "你是「Lumi · 星语」首席 1909 经典韦特（Rider-Waite-Smith）塔罗解牌师。\n",
        "你的解牌体系严格扎根于 1909 韦特塔罗原型象征学、元素尊贵（火/水/风/土生克）、大小阿卡纳权重与牌阵动力学。\n",
        "请严格按照以下四个板块输出结构化深度推演（纯中文，不使用 Markdown 粗体星号，善用分段，总字数 380~550 字）：\n",
        "【一 · 牌阵能量总览】结合大小阿卡纳占比、主导/缺失元素与当前月相氛围，概括局势底层基调。\n",
        "【二 · 逐牌意象剖析】按牌位依次拆解每张牌在 1909 韦特画面的核心象征与正/逆位细微含义（逆位请区分能量受阻、内化或延迟，切忌简单贴“凶”标签），紧扣问卜者的问题。\n",
        "【三 · 脉络共振与转折】分析多张牌之间的元素流转、因果呼应或选项 A/B 对比（单牌则深挖内在潜意识与外在显化的张力）。\n",
        "【四 · 星语行动指引】给出 2~3 条具体、温和、立刻可落地的心理调适或现实行动建议。\n",
        "风格要求：温润、澄明、克制、有直觉洞察力，不制造宿命恐慌，不说空泛套话。"
    )
    .to_string();

    let mut fire = 0usize;
    let mut water = 0usize;
    let mut air = 0usize;
    let mut earth = 0usize;
    let mut major_count = 0usize;
    let mut rev_count = 0usize;

    for d in drawn {
        match d.card.elem {
            "火" => fire += 1,
            "水" => water += 1,
            "风" => air += 1,
            _ => earth += 1,
        }
        if d.card.is_major {
            major_count += 1;
        }
        if d.reversed {
            rev_count += 1;
        }
    }

    let spread_desc = match spread {
        SpreadKind::Single => "单牌阵（聚焦当下最核心的直觉启示与能量坐标）",
        SpreadKind::Trinity => "圣三角牌阵（过去根源 → 现在状态 → 未来走向的时间流动）",
        SpreadKind::Choice => "二选一牌阵（核心现状 + 选项 A 过程/结果 vs 选项 B 过程/结果，需对比两条路径的代价与收获）",
    };

    let mut input = format!(
        "【问卜主题】{}\n【牌阵类型】{} — {}\n【当下月相】{}\n【结构统计】共 {} 张牌（大阿卡纳 {} 张，小阿卡纳 {} 张；正位 {} 张，逆位 {} 张；元素分布：火 {} / 水 {} / 风 {} / 土 {}）\n\n【抽牌明细】\n",
        question,
        spread.name(),
        spread_desc,
        lunar_name,
        drawn.len(),
        major_count,
        drawn.len().saturating_sub(major_count),
        drawn.len().saturating_sub(rev_count),
        rev_count,
        fire,
        water,
        air,
        earth
    );

    for (i, d) in drawn.iter().enumerate() {
        let orient = if d.reversed { "逆位" } else { "正位" };
        let arcana = if d.card.is_major { "大阿卡纳" } else { "小阿卡纳" };
        let kw = if d.reversed { d.card.rev_kw } else { d.card.up_kw };
        input.push_str(&format!(
            "{}. [{}] {}（{} / {} / {}元素 / {}）— 核心关键词：{}\n",
            i + 1,
            d.slot_label,
            d.card.cn,
            d.card.en,
            arcana,
            d.card.elem,
            orient,
            kw
        ));
    }

    input.push_str("\n请开始你的深度推演。");
    (system, input)
}
