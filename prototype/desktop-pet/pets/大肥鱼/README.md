# 大肥鱼 · 鲸鱼娘

当前样机的默认角色。下表按[构建脚本](../../build.rs)写入顺序排列，帧号从 0 开始。图集从左到右、从上到下读取。具体播放顺序见[动作绘制](../../src/art.rs)。

| 帧号 | 素材 | 布局与用途 |
| --- | --- | --- |
| 0 | [whale.png](reference/whale.png) | 825 × 1100，默认立绘 |
| 1–9 | [poses.png](actions/poses.png) | 3 × 3，表情、睡眠与基础姿势 |
| 10–18 | [motion.png](actions/motion.png) | 3 × 3，步态、落地、听歌与比心 |
| 19–27 | [routines.png](actions/routines.png) | 3 × 3，翻页、进食与工作 |
| 28–36 | [expressions.png](expressions/expressions.png) | 3 × 3，视线、眨眼、摸头与坐下 |
| 37–45 | [gestures.png](actions/gestures.png) | 3 × 3，挥手、伸展与落地 |
| 46–54 | [acting.png](actions/acting.png) | 3 × 3，听歌、尾巴与思考 |
| 55–63 | [lift.png](actions/drag/lift.png) | 3 × 3，腰侧拎起 |
| 64–79 | [reactions.png](actions/reactions.png) | 4 × 4，连续挥手与摸头 |
| 80–95 | [daily.png](actions/daily.png) | 4 × 4，喝茶、拍照、闻花与送礼 |
| 96–99 | [dangle.png](actions/drag/dangle.png) | 2 × 2，倒 U 悬垂 |
| 100–102 | [bend.png](actions/drag/bend.png) | 2 × 2，取前三格作为弯腰过渡 |
| 103–112 | 构建时生成 | 悬垂表情与关节图层，见[裁切坐标](../../src/rig_bounds.rs) |
| 113–128 | [extras_a.png](actions/extras_a.png) | 4 × 4，蹦跳、摇尾、哈欠与看星星 |
| 129–144 | [extras_b.png](actions/extras_b.png) | 4 × 4，害羞、转圈、加油与晕乎乎 |
| 145 | [spin_back.png](actions/spin_back.png) | 314 × 314，转身背影 |
| 146–161 | [theater.png](actions/theater.png) | 4 × 4，逐行对应鞠躬致谢、追蝴蝶、打喷嚏、顶泡泡，定位见 [theater.rs](../../src/theater.rs) |
| 162–177 | [run.png](actions/run.png) | 4 × 4，前两行摆臂跑，后两行伸手追逐 |
| 178–193 | [home.png](actions/home.png) | 4 × 4，扫地、擦玻璃、浇花、抱鲸鱼 |
| 194–209 | [outdoors.png](actions/outdoors.png) | 4 × 4，钓鱼、撑伞、气球、望远镜 |

3 × 3 图集为 1254 × 1254，格距 418 像素，每格读取上方 418 × 411 像素。替换时保留格序和定位，新增图集时检查后续帧号。原画仅供本地验证，再分发授权未核实。
