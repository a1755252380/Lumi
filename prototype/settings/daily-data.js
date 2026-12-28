"use strict";
const dailyData = (() => {
  function localToday() {
    const now = new Date();
    return new Date(now.getFullYear(), now.getMonth(), now.getDate());
  }

  function formatDate(date) {
    const y = date.getFullYear();
    const m = String(date.getMonth() + 1).padStart(2, "0");
    const d = String(date.getDate()).padStart(2, "0");
    return `${y}-${m}-${d}`;
  }

  function addDays(base, offset) {
    const copy = new Date(base.getFullYear(), base.getMonth(), base.getDate() + offset);
    return formatDate(copy);
  }

  function createInitialState() {
    const today = localToday();
    return {
      dark: false,
      surface: "glass",
      viewport: "1260x760",
      widgetsEnabled: true,
      countdownEnabled: true,
      todoEnabled: true,
      todoHideDone: false,
      clipboardEnabled: true,
      todoFilter: "all",
      editingCountdownId: null,
      editingTodoId: null,
      countdownActiveIndex: 0,
      nextId: 100,
      countdownItems: [
        { id: 1, title: "年度总结提交", targetDate: addDays(today, 12) },
        { id: 2, title: "春节假期", targetDate: addDays(today, 38) },
        { id: 3, title: "项目里程碑复盘", targetDate: addDays(today, -3) },
      ],
      todos: [
        { id: 11, text: "确认日常工具原型交互细节", done: false },
        { id: 12, text: "整理本周会议纪要", done: false },
        { id: 13, text: "备份桌面小组件布局", done: true },
        { id: 14, text: "回复设计评审意见", done: false },
        { id: 15, text: "更新本地工作笔记", done: true },
      ],
    };
  }

  return {localToday, formatDate, addDays, createInitialState};
})();
