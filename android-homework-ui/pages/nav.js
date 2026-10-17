/* ============================================================
 * 作业统计安卓端 UI —— 页面导航路由
 * 依据 android-homework-ui.design 的 devMetadata.interactions 实现：
 *   domId → 目标页面（page-*），back-btn → 父级页
 * 所有页面均为同目录（pages/）下的独立 HTML，跳转采用相对路径。
 * ============================================================ */
(function () {
  'use strict';

  // 页面 id → 文件（与 .design 的 htmlSrc 一一对应）
  var PAGE_FILE = {
    'page-dashboard': 'dashboard.html',
    'page-assignment-list': 'assignment-list.html',
    'page-assignment-detail': 'assignment-detail.html',
    'page-student-detail': 'student-detail.html',
    'page-alerts': 'alerts.html'
  };

  // 当前页文件 → 返回目标（back-btn 用，对应设计的 hideEdge 返回语义）
  var BACK_TARGET = {
    'assignment-list.html': 'dashboard.html',
    'assignment-detail.html': 'assignment-list.html',
    'student-detail.html': 'assignment-detail.html',
    'alerts.html': 'dashboard.html'
  };

  // 设计交互：domId → 目标页面 id
  var NAV = {
    'nav-assignments': 'page-assignment-list',
    'nav-alerts': 'page-alerts',
    'nav-dashboard': 'page-dashboard',
    'card-student-1': 'page-student-detail',
    'btn-view-all': 'page-alerts',
    'assignment-1': 'page-assignment-detail',
    'student-row-1': 'page-student-detail',
    'student-row-3': 'page-student-detail',
    'alert-card-1': 'page-student-detail'
  };

  function currentFile() {
    var path = window.location.pathname || '';
    var parts = path.split('/');
    return parts[parts.length - 1] || '';
  }

  function navigate(file, pageId) {
    if (!file) return;
    // 通知外层预览页（若有）同步 hash 深链
    try {
      if (pageId && window.parent && window.parent !== window) {
        window.parent.postMessage({ hwPage: pageId }, '*');
      }
    } catch (err) { /* 跨域或独立打开时忽略 */ }
    // 离开转场：淡出后跳转（hideEdge 的 tab/back 同样走此路径，仅不做侧滑动画）
    if (document.body) document.body.classList.add('page-leaving');
    window.setTimeout(function () {
      window.location.href = file;
    }, 120);
  }

  function navigatePage(pageId) {
    navigate(PAGE_FILE[pageId], pageId);
  }

  // 进入/离开转场样式（仅改 opacity，避免影响 position:fixed 底部导航）
  function injectTransitionStyle() {
    if (document.getElementById('hw-nav-transition')) return;
    var s = document.createElement('style');
    s.id = 'hw-nav-transition';
    s.textContent =
      '@keyframes hwPageEnter{from{opacity:0}to{opacity:1}}' +
      '.page-entering{animation:hwPageEnter .2s ease both}' +
      '.page-leaving{opacity:0;transition:opacity .12s ease}';
    document.head.appendChild(s);
  }

  function wire() {
    injectTransitionStyle();
    if (document.body) document.body.classList.add('page-entering');

    Object.keys(NAV).forEach(function (domId) {
      var el = document.querySelector('[data-dom-id="' + domId + '"]');
      if (!el) return;
      el.style.cursor = 'pointer';
      el.addEventListener('click', function (e) {
        e.preventDefault();
        navigatePage(NAV[domId]);
      });
    });

    var back = document.querySelector('[data-dom-id="back-btn"]');
    if (back) {
      back.style.cursor = 'pointer';
      back.addEventListener('click', function (e) {
        e.preventDefault();
        var target = BACK_TARGET[currentFile()] || 'dashboard.html';
        // 反向查 pageId 以便同步外层 hash
        var pageId = null;
        for (var k in PAGE_FILE) { if (PAGE_FILE[k] === target) { pageId = k; break; } }
        navigate(target, pageId);
      });
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', wire);
  } else {
    wire();
  }
})();
