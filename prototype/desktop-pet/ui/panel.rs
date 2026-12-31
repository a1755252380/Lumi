slint::slint! {
 #[edition = "1.19"]
 component KeyButton inherits Rectangle {
    in property<string> label;
    in property<bool> selected;
    in property<bool> danger;
    callback hit();
    height: 36px;
    border-radius: 10px;
    border-width: 1px;
    border-color: focus.has-focus ? #13448f : root.selected ? #1460bc : #d4e2ef;
    background: root.selected ? (tap.has-hover ? #104f9e : #1764c4) :
        tap.pressed ? #cce6ff : tap.has-hover ? #e5f3ff : #ffffff;
    
    accessible-role: button;
    accessible-label: root.label;
    accessible-action-default => {root.hit();}
    Text {text:root.label;horizontal-alignment:center;vertical-alignment:center;
        color:root.selected ? white : root.danger ? #b13647 : #23466a;}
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
    title:"LumiPet · 鲸鱼娘";
    width:404px; height:568px;
    background:#f4f9ff;
    default-font-size:13px;
    in property<image> portrait;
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
        Heading {x:148px;y:20px;height:30px;text:"鲸鱼娘";font-size:23px;}
        Hint {x:238px;y:22px;height:28px;text:"蓝色大肥鱼";}
        Text {x:148px;y:54px;height:22px;color:#154d83;text:(root.absent ? "已隐藏" : root.linked>=0 ? "模拟联动" : root.stopped ? "已暂停" : root.manual ? "动作预览" : "自由陪伴") + "  ·  " + root.pose;}
        HorizontalLayout {x:148px;y:83px;width:204px;spacing:8px;
            KeyButton {height:32px;label:root.absent ? "显示桌宠" : root.manual || root.stopped ? "恢复自动" : "摸摸头";selected:true;hit=>{root.action(root.absent ? 60 : root.manual || root.stopped ? 23 : 57);}}
            KeyButton {height:32px;label:"召回桌宠";hit=>{root.action(2);}}
        }
    }
    HorizontalLayout {x:16px;y:158px;width:372px;spacing:8px;
        for name[i] in ["陪伴","动作","联动","工具"]:KeyButton {label:name;selected:root.tab==i;hit=>{root.tab=i;}}
    }
    Rectangle {
        x:16px;y:208px;width:372px;height:264px;background:white;border-radius:16px;
        border-width:1px;border-color:#dfeaf5;
        if root.tab==0:Rectangle {
            Heading {x:16px;y:14px;height:22px;text:"活动范围";}
            Hint {x:104px;y:14px;height:22px;text:root.activity;}
            HorizontalLayout {x:16px;y:44px;width:340px;spacing:6px;
                for name[i] in ["固定位置","沿边巡游","附近活动"]:KeyButton {label:name;selected:root.mode==i;hit=>{root.action(50+i);}}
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
            Heading {x:16px;y:12px;height:22px;text:"动作图鉴";}
            Hint {x:104px;y:12px;height:22px;text:"点击预览，暂停时可在工具页逐帧查看";}
            for name[i] in ["干饭","翻书","听歌","工作","飘爱心","伸懒腰","招呼","思考","打盹","入睡","醒来","蹭手","待机","注视","拎起","下落","坐稳","吹泡泡","喷水"]:KeyButton {
                x:16px+mod(i,4)*87px;y:40px+floor(i/4)*35px;width:79px;height:30px;
                label:name;selected:root.pose==name;hit=>{root.action([43,44,49,41,47,48,42,56,40,13,14,12,10,11,15,16,17,45,46][i]);}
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
    Hint {x:18px;y:474px;width:368px;height:40px;wrap:word-wrap;text:root.feedback=="" ? root.pass || root.absent ? "右键托盘图标可召回桌宠并恢复鼠标操作。" : "滚轮调整大小，拖到窗口上沿即可停靠。" : root.feedback;}
    HorizontalLayout {x:16px;y:516px;width:372px;spacing:10px;
        KeyButton {width:112px;label:"退出桌宠";danger:true;hit=>{root.action(3);}}
        KeyButton {label:"收起面板";selected:true;hit=>{root.action(32);}}
    }
 }
}


