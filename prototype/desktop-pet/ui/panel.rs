slint::slint! {
 #[edition = "1.19"]
 component KeyButton inherits Rectangle {
    in property<string> label;
    in property<bool> selected;
    in property<bool> danger;
    in property<image> icon;
    in property<bool> illustrated;
    in property<bool> navigation;

    callback hit();
    height:36px;
    border-radius: 10px;
    border-width: 1px;
    border-color: focus.has-focus ? #13448f : root.selected ? #4386d7 : root.navigation ? transparent : #d4e2ef;
    background: root.illustrated && root.selected ? #e0f1ff : root.selected ? (tap.has-hover ? #104f9e : #1764c4) :
        tap.pressed ? #cce6ff : tap.has-hover ? #e5f3ff : root.navigation ? transparent : #ffffff;

    accessible-role: button;
    accessible-label: root.label;
    accessible-action-default => {root.hit();}
    if root.illustrated: Image {x:(parent.width - 50px)/2;y:1px;width:50px;height:50px;source:root.icon;}
    Text {y:root.illustrated ? 48px : 0px;height:root.illustrated ? 20px : root.height;width:root.width;font-size:root.illustrated ? 12px : 13px;text:root.label;horizontal-alignment:center;vertical-alignment:center;
        color:root.illustrated && root.selected ? #14539f : root.selected ? white : root.danger ? #b13647 : #23466a;}
    focus := FocusScope {
        key-pressed(e) => {
            if (e.text == Key.Return || e.text == " ") {root.hit(); return accept;}
            return reject;
        }
    }
    tap := TouchArea {mouse-cursor:pointer;clicked=>{root.hit();}}
 }
 component Heading inherits Text { font-size:14px;font-weight:700;color:#173858;vertical-alignment:center;}
 component Hint inherits Text {font-size:12px;color:#456481;vertical-alignment:center;}
 export component Panel inherits Window {
    in property<bool> future;
    title:root.future ? "LumiPet · 未来" : "LumiPet · 鲸鱼娘";
    width:404px; height:568px;
    background:#f4f9ff;
    default-font-size:13px;
    in property<image> portrait;
    in property<[image]> icons;
    in property<float> progress;
    in-out property<int> page:0;
    in property<string> activity;
    in property<string> pose;
    in property<string> size-label;
    in property<int> mode;
    in property<int> rate;
    in property<bool> quiet;
    in property<bool> learn;
    in property<string> state-text;
    in property<string> feedback;
    in property<bool> looping;
    in property<bool> stopped;
    in property<bool> zones;
    in property<bool> manual;
    in property<bool> absent;
    in property<bool> reduced;
    in property<bool> pass;
    in property<bool> dangle;
    in property<int> linked;
    in-out property<int> tab:0;
    callback action(int);
    Rectangle {
        x:16px;y:16px;width:372px;height:128px;border-radius:20px;
        background:@linear-gradient(110deg,#d9f7ff,#b6deff);
        for i in 4:Rectangle {
            x: [14px,112px,125px,337px][i];y:[43px,23px,39px,18px][i];
            width:[10px,14px,7px,18px][i];height:self.width;
            border-radius:9px;border-color:#ffffffad;border-width:1.5px;background:#ffffff42;
        }
        Image {x:4px;y:1px;width:126px;height:126px;source:root.portrait;}
        Heading {x:148px;y:20px;height:30px;text:root.future ? "未来" : "鲸鱼娘";font-size:23px;}
        Hint {x:222px;y:22px;height:28px;text:root.future ? "未完之环" : "蓝色大肥鱼";}
        KeyButton {x:288px;y:20px;width:68px;height:30px;label:"切换角色";hit=>{root.action(59);}}
        Text {x:148px;y:54px;height:22px;color:#154d83;text:(root.absent ? "已隐藏" : root.linked>=0 ? "模拟联动" : root.stopped ? "已暂停" : root.manual ? "动作预览" : "自由陪伴") + "  ·  " + root.pose;}
        HorizontalLayout {x:148px;y:83px;width:204px;spacing:8px;
            KeyButton {height:32px;label:root.absent ? "显示桌宠" : root.manual || root.stopped ? "恢复自动" : "摸摸头";selected:true;hit=>{root.action(root.absent ? 60 : root.manual || root.stopped ? 23 : 57);}}
            KeyButton {height:32px;label:"召回桌宠";hit=>{root.action(2);}}
        }
    }
    Rectangle {x:16px;y:156px;width:372px;height:40px;background:#e4eef9;border-radius:12px;}
    HorizontalLayout {x:18px;y:158px;width:368px;spacing:3px;
        for name[i] in ["陪伴","动作","联动","工具"]:KeyButton {label:name;navigation:true;selected:root.tab==i;hit=>{root.tab=i;}}
    }
    Rectangle {
        x:16px;y:208px;width:372px;height:264px;background:white;border-radius:16px;
        border-width:1px;border-color:#dfeaf5;
        if root.tab==0:Rectangle {
            Heading {x:16px;y:14px;height:22px;text:"活动范围";}
            Hint {x:104px;y:14px;height:22px;text:root.activity;}
            HorizontalLayout {x:16px;y:44px;width:340px;spacing:6px;
                for name[i] in ["固定位置","沿边巡游","附近活动","全屏活动"]:KeyButton {label:name;selected:root.mode==i;hit=>{root.action(i==3 ? 58 : 50+i);}}
            }
            Heading {x:16px;y:92px;height:36px;text:"桌宠大小";}
            HorizontalLayout {x:182px;y:92px;width:174px;height:36px;spacing:8px;
                KeyButton {width:48px;label:"缩小";hit=>{root.action(28);}}
                Heading {text:root.size-label;horizontal-alignment:center;}
                KeyButton {width:48px;label:"放大";hit=>{root.action(29);}}
            }
            Rectangle {x:16px;y:140px;width:340px;height:1px;background:#e4edf6;}
            for name[i] in ["安静陪伴","记住摸头习惯"]:Rectangle {
                x:16px;y:150px+i*54px;width:340px;height:48px;
                Heading {x:0;y:0;text:name;height:22px;}
                Hint {x:0;y:23px;height:20px;text:i==0 ? "暂停巡游和主动招呼" : "仅在本机记录次数，关闭会清除";}
                KeyButton {x:268px;y:6px;width:72px;selected:i==0 ? root.quiet : root.learn;label:self.selected ? "已开启" : "已关闭";hit=>{root.action(53+i);}}
            }
        }
        if root.tab==1:Rectangle {
            HorizontalLayout {x:12px;y:9px;width:348px;spacing:3px;
                for title[i] in ["日常生活","休闲时光","互动拖放","趣味彩蛋","小剧场","新日常"]:KeyButton {label:title;height:29px;selected:root.page==i;hit=>{root.page=i;}}
            }
            for name[i] in ["待机","干饭","翻书","工作","打盹","入睡","醒来","伸懒腰","喝茶","闻花","拍照","送礼物","听歌","思考","吹泡泡","喷水","注视","蹭手","招呼","飘爱心","倒 U 拎起","腰侧拎起","下落","坐稳","蹦蹦跳","摇尾巴","打哈欠","看星星","害羞","转圈圈","加油","晕乎乎","追蝴蝶","打喷嚏","许愿","顶泡泡","侧边探头","冒头招手","急刹车","鞠躬致谢","扫扫地","擦玻璃","浇花","抱小鲸","钓小鱼","雨中跳","气球飞","望远镜"]: Rectangle {
                x:12px+mod(i,4)*89px;y:45px+mod(floor(i/4),2)*77px;width:81px;height:71px;
                if floor(i/8)==root.page : KeyButton {
                    width:81px;height:71px;illustrated:true;label:name;
                    icon:root.icons[[0,11,12,9,8,3,4,16,19,21,20,22,17,18,13,14,1,2,10,15,47,5,6,7,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46][i]];
                    selected:root.pose==name;
                    hit=>{root.action([10,43,44,41,40,13,14,48,80,82,81,83,49,56,45,46,11,12,42,47,84,15,16,17,85,86,87,88,89,90,91,92,93,94,95,96,97,98,99,100,101,102,103,104,105,106,107,108][i]);}
                }
            }
            Rectangle {x:12px;y:203px;width:348px;height:4px;border-radius:2px;background:#e5eff9;
                Rectangle {x:0;width:parent.width*root.progress;height:4px;background:#2879da;border-radius:2px;}
            }
            KeyButton {x:16px;y:218px;width:166px;label:root.looping ? "循环已开启" : "循环播放";selected:root.looping;hit=>{root.action(22);}}
            KeyButton {x:190px;y:218px;width:166px;label:root.stopped ? "继续播放" : "暂停";hit=>{root.action(20);}}
        }
        if root.tab==2:Rectangle {
            Heading {x:16px;y:12px;height:22px;text:"模拟联动";}
            Hint {x:100px;y:12px;height:22px;text:root.absent ? "请先显示桌宠" : root.quiet ? "请先关闭安静陪伴" : "仅在本机演示，不连接真实服务";}
            for name[i] in ["灵动岛","音乐","专注","聊天"]:Rectangle {
                x:16px;y:44px+i*44px;width:340px;height:36px;
                Heading {x:0;y:0;height:36px;text:name;}
                KeyButton {x:90px;width:120px;label:["进入","播放","开始","等待消息"][i];selected:root.linked==i;hit=>{root.action(70+i*2);}}
                KeyButton {x:220px;width:120px;label:["离开","暂停","结束","收到回应"][i];hit=>{root.action(71+i*2);}}
            }
            KeyButton {x:16px;y:218px;width:340px;height:32px;label:"停止模拟，恢复自动陪伴";hit=>{root.action(23);}}
        }
        if root.tab==3:Rectangle {
            Hint {x:16px;y:10px;width:340px;height:62px;text:root.state-text;wrap:word-wrap;}
            HorizontalLayout {x:16px;y:80px;width:340px;spacing:6px;
                for name[i] in ["0.25×","0.5×","1×","2×"]:KeyButton {label:name;selected:root.rate==i;hit=>{root.action(24+i);}}
            }
            HorizontalLayout {x:16px;y:124px;width:340px;spacing:6px;
                KeyButton {label:root.stopped ? "播放" : "暂停";hit=>{root.action(20);}}
                KeyButton {label:"下一帧";hit=>{root.action(21);}}
                KeyButton {label:"恢复自动";hit=>{root.action(23);}}
            }
            HorizontalLayout {x:16px;y:168px;width:340px;spacing:6px;
                KeyButton {label:root.zones ? "隐藏热区" : "显示热区";selected:root.zones;hit=>{root.action(30);}}
                KeyButton {label:"重载参数";hit=>{root.action(31);}}
                KeyButton {label:"重置习惯";hit=>{root.action(55);}}
            }
            HorizontalLayout {x:16px;y:212px;width:340px;spacing:6px;
                KeyButton {label:root.absent ? "显示桌宠" : "隐藏桌宠";selected:root.absent;hit=>{root.action(60);}}
                KeyButton {label:root.pass ? "取消穿透" : "鼠标穿透";selected:root.pass;hit=>{root.action(61);}}
                KeyButton {label:root.reduced ? "恢复动效" : "减少动效";selected:root.reduced;hit=>{root.action(62);}}
            }
        }
    }
    Hint {x:18px;y:474px;width:368px;height:40px;wrap:word-wrap;text:root.feedback=="" ? root.tab==1 && root.page==2 ? (root.dangle ? "拖动时用倒 U 拎起，点击腰侧拎起可切换。" : "拖动时用腰侧拎起，点击倒 U 拎起可切换。") : root.tab==1 && root.page==4 ? "追蝶范围跟随「陪伴」页设置，固定位置时原地演示。" : root.tab==1 && root.page==5 ? "气球会升空再落回原位。选择附近、沿边或全屏活动可边走边扫。" : root.tab==1 ? "点击动作预览，暂停后可在工具页逐帧查看。" : root.pass || root.absent ? "右键托盘图标可召回桌宠并恢复鼠标操作。" : "滚轮调整大小，拖到窗口上沿即可停靠。" : root.feedback;}
    HorizontalLayout {x:16px;y:516px;width:372px;spacing:10px;
        KeyButton {width:112px;label:"退出桌宠";danger:true;hit=>{root.action(3);}}
        KeyButton {label:"收起面板";selected:true;hit=>{root.action(32);}}
    }
 }
}
