/* Anime Vinyl - Anime Poster / 電影特典情報模組
 * 獨立於 app.js；路由 #poster, #poster/cinema/{id}
 */
(function () {
  'use strict';

  var $ = function (id) { return document.getElementById(id); };
  var authAPI = null, dbAPI = null, currentUser = null;
  var movies = [], bonuses = [], cinemas = [], branches = [], reports = [], favorites = [];
  var mySubs = { movies: [], bonuses: [], stock_reports: [] };
  var activeTab = 'movies', searchText = '', busy = false, lastRefresh = 0;
  var cinemaCityFilter = ''; 
  var currentCinemaId = null; 

  var ADMIN_UIDS = ['CHcuRjAB6eWdmIiV9QGH209mSa93'];

  // 這裡保留你原本的全台影城清單
  var DEFAULT_CINEMAS = {
    "台北市": ["台北信義威秀影城","MUVIE CINEMAS 台北松仁","誠品電影院","台北大巨蛋秀泰影城","喜樂時代影城南港店","台北南港 LaLaport 威秀影城","台北京站威秀影城","總督影城","微風影城","哈拉影城","國賓大戲院","樂聲影城","台北獅子林新光影城","台北真善美劇院","台北西門威秀影城","喜樂時代影城今日店","百老匯數位影城","光點華山電影館","台北長春國賓影城","台北欣欣秀泰影城","光點台北電影館","美麗華大直影城","美麗新大直皇家影城","台北天母新光影城","景美佳佳戲院"],
    "新北市": ["中和環球威秀影城","喜樂時代影城永和店","鴻金寶麻吉影城","晶冠廣場國賓影城","國家電影及視聽文化中心","天台影城","林口昕境國賓影城","林口 MITSUI OUTLET PARK 威秀影城","淡水禮萊國賓影城","板橋大遠百威秀影城","府中15新北市紀錄片放映院","樹林秀泰影城","土城秀泰影城","新店裕隆城威秀影城"],
    "基隆市": ["基隆秀泰影城"],
    "宜蘭縣": ["新月豪華影城","日新戲院","日新戲院統一廳"],
    "桃園市": ["桃園統領威秀影城","桃園桃知道威秀影城","桃園站前 in89 統領影城","八德置地國賓影城","美麗新台茂影城","桃園青埔新光影城","星橋國際影城","威尼斯影城","中壢光影電影館","桃園光影文化館"],
    "新竹市": ["新竹大遠百威秀影城","新竹巨城威秀影城"],
    "新竹縣": ["百老匯數位影城（竹北店）"],
    "苗栗縣": ["尚順威秀影城"],
    "台中市": ["台中中港新光影城","台中大遠百威秀影城","MUVIE CINEMAS 台中 TIGER CITY","台中文心秀泰影城","台中站前秀泰影城","台中 iFG 遠雄廣場威秀影城","王牌映画影城","日日新影城","親親影城","台中豐原 in89 豪華影城","中山73影視藝文空間","時代數位3D影城","台中麗寶秀泰影城","全球影城"],
    "彰化縣": ["員林影城"],
    "南投縣": ["南投戲院","山明影城"],
    "雲林縣": ["環球中華影城","雲林北港秀泰影城"],
    "嘉義市": ["嘉年華影城","嘉義秀泰影城","嘉義影食滙 in89 豪華影城"],
    "台南市": ["台南大遠百威秀影城","台南 Focus 威秀影城","台南南紡威秀影城","台南西門新光影城","台南仁德秀泰影城","南台影城","全美戲院","麻豆戲院"],
    "高雄市": ["高雄大遠百威秀影城","高雄 SKM Park 國賓影城","高雄義大國賓影城","高雄大立 in89 豪華影城","高雄鹽埕 in89 駁二電影院","台鋁影城","喜樂時代影城高雄總圖店","環球影城","高雄岡山秀泰影城","高雄夢時代秀泰影城","內惟藝術中心","高雄市電影館"],
    "屏東縣": ["屏東環球國賓影城","屏東數位影城"],
    "花蓮縣": ["花蓮秀泰影城","花蓮鐵道電影院","花蓮新天堂威秀影城"],
    "台東縣": ["台東秀泰影城"],
    "澎湖縣": ["澎湖昇恆昌 in89 豪華數位影城"],
    "金門縣": ["金獅影城","國賓影城（金門昇恆昌金湖廣場）"]
  };

  function isAdmin() { return !!currentUser && ADMIN_UIDS.indexOf(currentUser.uid) !== -1; }
  function esc(v) { return String(v == null ? '' : v).replace(/[&<>"']/g, function (c) { return ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]); }); }
  // 只允許 http(s) 圖片網址，擋掉 javascript:、data: 等非預期協定
  function safeUrl(u) { u = String(u == null ? '' : u).trim(); return /^https?:\/\//i.test(u) ? u : ''; }
  function uid() { return (window.crypto && crypto.randomUUID) ? crypto.randomUUID() : Date.now().toString(36) + Math.random().toString(36).slice(2, 10); }
  function stamp() { return new Date().toISOString(); }
  function dateText(v) { if (!v) return '未提供'; var d = new Date(v); return isNaN(d) ? '未提供' : d.toLocaleDateString('zh-TW'); }
  function notify(message, ms) {
    var t = $('toast');
    if (t) { t.textContent = message; t.hidden = false; clearTimeout(notify.timer); notify.timer = setTimeout(function () { t.hidden = true; }, ms || 3500); }
    else window.alert(message);
  }
  function db() { return dbAPI && dbAPI.db; }
  function col(name) { return dbAPI.collection(db(), name); }
  function doc(name, key) { return dbAPI.doc(db(), name, key); }
  function set(name, key, data, mergeOpt) { return dbAPI.setDoc(doc(name, key), data, mergeOpt); }
  function rows(snap) { var out = []; snap.forEach(function (d) { out.push(Object.assign({ id: d.id }, d.data())); }); return out; }

  // 管理員功能開關（由 app.js 提供）。回傳 true 代表可以繼續；停用或使用者取消時會自動跳出彈窗。
  // app.js 沒載入時不擋（真正的限制在 Firestore 規則）。
  function gatePoster() {
    if (window.AVFeatures && typeof window.AVFeatures.gate === 'function') {
      return window.AVFeatures.gate('poster').then(function (r) { return r === 'ok'; });
    }
    return Promise.resolve(true);
  }

  function canDelete(item, ownerField) {
    if (!currentUser || !item) return false;
    if (isAdmin()) return true;
    var owner = item[ownerField || 'createdBy'];
    return owner === currentUser.uid;
  }

  function checkCooldown() {
    var last = localStorage.getItem('anime-vinyl:report-cooldown');
    if (last) {
      var diff = Date.now() - parseInt(last, 10);
      if (diff < 180000) {
        var left = Math.ceil((180000 - diff) / 1000);
        notify('為了防止洗版，請等待 ' + left + ' 秒後再回報。', 5000);
        return false;
      }
    }
    return true;
  }
  function setCooldown() { localStorage.setItem('anime-vinyl:report-cooldown', Date.now().toString()); }

  function showPosterRoute() {
    var isPoster = location.hash === '#poster' || location.hash.indexOf('#poster/') === 0;
    var view = $('viewPoster'); if (!view) return;
    view.hidden = !isPoster;
    
    if (isPoster) {
      ['viewEdit','viewPlay','viewError','viewHome','viewNfc','viewExplore'].forEach(function (x) { var el = $(x); if (el) el.hidden = true; });
      document.body.classList.remove('play-mode');
      
      var match = location.hash.match(/^#poster\/cinema\/(.+)$/);
      if (match) { currentCinemaId = match[1]; activeTab = 'cinema-detail'; } 
      else { currentCinemaId = null; if (activeTab === 'cinema-detail') activeTab = 'cinemas'; }
      render();
    }
  }

  async function refreshData(force) {
    if (!dbAPI || !db()) return;
    if (busy && !force) return;
    if (!force && Date.now() - lastRefresh < 1500) return;
    busy = true;
    try {
      if (window.AVApi && window.AVApi.isConfigured()) {
        // Staged migration: reads use Rust only after an API base URL is
        // explicitly configured. Writes remain on the existing Firestore path.
        var apiRows = await Promise.all([
          window.AVApi.poster.list('movies', { limit: 300 }),
          window.AVApi.poster.list('bonuses', { limit: 500 }),
          window.AVApi.poster.list('cinemas', { limit: 200 }),
          window.AVApi.poster.list('branches', { limit: 800 }),
          window.AVApi.poster.list('stock_reports', { limit: 800 })
        ]);

        movies = apiRows[0].filter(function(m) {
          return m.status === 'published' || isAdmin() || m.createdBy === (currentUser ? currentUser.uid : null);
        });
        bonuses = apiRows[1];
        cinemas = apiRows[2];
        branches = apiRows[3];
        reports = apiRows[4];

        if (currentUser) {
          favorites = await window.AVApi.poster.listFavorites({ limit: 300 });
          await loadMySubs();
        } else {
          favorites = [];
          mySubs = { movies: [], bonuses: [], stock_reports: [] };
        }
      } else {
        // Original Firebase SDK path remains the default and fallback.
        var snaps = await Promise.all([
          dbAPI.getDocs(dbAPI.query(col('movies'), dbAPI.limit(300))),
          dbAPI.getDocs(dbAPI.query(col('bonuses'), dbAPI.limit(500))),
          dbAPI.getDocs(dbAPI.query(col('cinemas'), dbAPI.limit(200))),
          dbAPI.getDocs(dbAPI.query(col('branches'), dbAPI.limit(800))),
          dbAPI.getDocs(dbAPI.query(col('stock_reports'), dbAPI.limit(800)))
        ]);

        var allMovies = rows(snaps[0]);
        movies = allMovies.filter(function(m) {
          return m.status === 'published' || isAdmin() || m.createdBy === (currentUser ? currentUser.uid : null);
        });

        bonuses = rows(snaps[1]);
        cinemas = rows(snaps[2]);
        branches = rows(snaps[3]);
        reports = rows(snaps[4]);

        if (currentUser) {
          var fs = await dbAPI.getDocs(dbAPI.query(col('favorites'), dbAPI.where('uid', '==', currentUser.uid), dbAPI.limit(300)));
          favorites = rows(fs);
          await loadMySubs();
        } else {
          favorites = [];
          mySubs = { movies: [], bonuses: [], stock_reports: [] };
        }
      }
      lastRefresh = Date.now(); render();
    } catch (e) {
      console.error('載入失敗', e); posterMessage('讀取資料失敗：' + (e.code || e.message), true);
    } finally { busy = false; }
  }

  async function loadMySubs() {
    if (!currentUser) return;
    try {
      if (window.AVApi && window.AVApi.isConfigured()) {
        var apiMine = await Promise.all([
          window.AVApi.poster.listMine('movies', { limit: 100 }),
          window.AVApi.poster.listMine('bonuses', { limit: 200 }),
          window.AVApi.poster.listMine('stock_reports', { limit: 200 })
        ]);
        mySubs.movies = apiMine[0];
        mySubs.bonuses = apiMine[1];
        mySubs.stock_reports = apiMine[2];
      } else {
        var ms = await dbAPI.getDocs(dbAPI.query(col('movies'), dbAPI.where('createdBy', '==', currentUser.uid), dbAPI.limit(100)));
        var bs = await dbAPI.getDocs(dbAPI.query(col('bonuses'), dbAPI.where('createdBy', '==', currentUser.uid), dbAPI.limit(200)));
        var rs = await dbAPI.getDocs(dbAPI.query(col('stock_reports'), dbAPI.where('reporterUid', '==', currentUser.uid), dbAPI.limit(200)));
        mySubs.movies = rows(ms); mySubs.bonuses = rows(bs); mySubs.stock_reports = rows(rs);
      }
    } catch (e) {}
  }

  function posterMessage(text, error) {
    var app = $('posterApp'); if (!app) return;
    app.innerHTML = '<div class="poster-notice ' + (error ? 'error' : '') + '">' + esc(text) + '</div>';
  }

  function header() {
    var adminNote = isAdmin() ? '<div class="poster-notice" style="margin-bottom:12px">✅ 管理員模式</div>' : '';
    if (activeTab === 'cinema-detail') return '<div style="margin-bottom:12px"><a href="#poster" style="color:var(--accent); text-decoration:none; font-size:14px;">← 返回影城列表</a></div>';

    return '<section class="poster-hero"><div><span class="poster-kicker">ANIME VINYL</span><h2>電影特典情報</h2><p>查詢電影特典、影城分店回報與最新收藏情報。</p></div><div class="poster-hero-mark">🎬</div></section>' +
      adminNote +
      '<div class="poster-toolbar"><input id="posterSearch" type="search" placeholder="搜尋電影、作品或特典…" value="' + esc(searchText) + '"><button class="poster-btn primary" data-action="add-movie">＋ 新增電影／特典</button></div>' +
      '<nav class="poster-tabs">' +
        '<button data-tab="movies" class="' + (activeTab === 'movies' ? 'active' : '') + '">電影情報</button>' +
        '<button data-tab="bonuses" class="' + (activeTab === 'bonuses' ? 'active' : '') + '">特典列表</button>' +
        '<button data-tab="cinemas" class="' + (activeTab === 'cinemas' ? 'active' : '') + '">影城分店</button>' +
        '<button data-tab="reports" class="' + (activeTab === 'reports' ? 'active' : '') + '">最新回報</button>' +
        (currentUser ? '<button data-tab="mine" class="' + (activeTab === 'mine' ? 'active' : '') + '">我的提交</button>' : '') +
        (isAdmin() ? '<button data-tab="admin" class="' + (activeTab === 'admin' ? 'active' : '') + '">管理後台</button>' : '') +
      '</nav>';
  }

  function movieCard(m) {
    var count = bonuses.filter(function (b) { return b.movieId === m.id; }).length;
    var delBtn = canDelete(m, 'createdBy') ? '<button type="button" class="poster-btn danger" data-del="movies" data-id="' + esc(m.id) + '" title="刪除電影" onclick="event.stopPropagation()">🗑</button>' : '';
    var statusTag = '';
    if (m.status === 'pending') statusTag = '<span class="poster-status unknown" style="position:absolute;top:8px;left:8px">待審核</span>';
    if (m.status === 'rejected') statusTag = '<span class="poster-status soldout" style="position:absolute;top:8px;left:8px">已拒絕</span>';
    var pu = safeUrl(m.posterUrl);

    return '<div class="poster-card-wrap" style="position:relative">' + statusTag +
      '<button class="poster-card" data-action="movie" data-id="' + esc(m.id) + '">' +
        (pu ? '<img src="' + esc(pu) + '" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.style.display=\'none\'">' : '<span class="poster-placeholder">🎞️</span>') +
        '<span class="poster-card-copy"><strong>' + esc(m.title) + '</strong><small>' + esc(m.releaseDate ? dateText(m.releaseDate) + ' 上映' : '上映日期未提供') + '</small><small>' + count + ' 項特典情報</small></span>' +
      '</button>' +
      (delBtn ? '<div style="position:absolute;top:8px;right:8px;z-index:2">' + delBtn + '</div>' : '') +
    '</div>';
  }

  function statusFor(bonusId, branchId) {
    var found = reports.filter(function (r) { return r.bonusId === bonusId && r.branchId === branchId; }).sort(function (a,b) { return new Date(b.createdAt) - new Date(a.createdAt); })[0];
    if (!found) return { label: '尚未確認', cls: 'unknown' };
    var age = Date.now() - new Date(found.createdAt).getTime();
    var expired = !isFinite(age) || age > 24 * 60 * 60 * 1000;
    return { label: expired ? '資訊已過期' : found.stockStatus, cls: expired ? 'unknown' : (found.stockStatus === '尚有庫存' ? 'available' : found.stockStatus === '已兌換完畢' ? 'soldout' : 'unknown') };
  }

  function bonusCard(b) {
    var m = movies.find(function (x) { return x.id === b.movieId; });
    var delBtn = canDelete(b, 'createdBy') ? '<button type="button" class="poster-btn danger" data-del="bonuses" data-id="' + esc(b.id) + '" title="刪除特典">🗑</button>' : '';
    var iu = safeUrl(b.imageUrl);
    return '<article class="poster-bonus" style="position:relative">' + (delBtn ? '<div style="position:absolute;top:10px;right:10px;z-index:2">' + delBtn + '</div>' : '') +
      '<div class="poster-bonus-top">' + (iu ? '<img src="' + esc(iu) + '" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.style.display=\'none\'">' : '<span class="poster-placeholder small">🎁</span>') +
        '<div><strong>' + esc(b.title) + '</strong><small>' + esc(m ? m.title : '電影資料') + ' · ' + esc(b.type || '其他特典') + '</small><small>' + esc(dateText(b.startDate)) + ' ～ ' + esc(dateText(b.endDate)) + '</small></div></div>' +
      '<p>' + esc(b.conditions || '兌換條件未提供') + '</p>' +
      '<div class="poster-bonus-foot"><span>' + branches.length + ' 間分店</span><button class="poster-btn" data-action="report" data-id="' + esc(b.id) + '">回報庫存</button></div>' +
      '<div class="poster-branch-status">' + branches.slice(0, 4).map(function (br) { var s = statusFor(b.id, br.id); return '<span><b>' + esc(br.name) + '</b><i class="poster-status ' + s.cls + '">' + esc(s.label) + '</i></span>'; }).join('') + '</div></article>';
  }

  function renderMovies() {
    var q = searchText.toLowerCase();
    var list = movies.filter(function (m) { return (m.title + ' ' + (m.alias || '')).toLowerCase().indexOf(q) !== -1; });
    return '<div class="poster-section-head"><h3>最新電影</h3><span>' + list.length + ' 部</span></div><div class="poster-movie-grid">' +
      (list.length ? list.map(movieCard).join('') : '<p class="poster-empty">目前沒有符合條件的電影。</p>') + '</div>';
  }

  function renderBonuses() {
    var q = searchText.toLowerCase();
    var list = bonuses.filter(function (b) { var m = movies.find(function (x) { return x.id === b.movieId; }); return (b.title + ' ' + (m ? m.title : '')).toLowerCase().indexOf(q) !== -1; });
    return '<div class="poster-section-head"><h3>電影特典</h3><span>' + list.length + ' 項</span></div><div class="poster-bonus-grid">' +
      (list.length ? list.map(bonusCard).join('') : '<p class="poster-empty">目前沒有符合條件的特典。</p>') + '</div>';
  }

  function renderCinemas() {
    var cities = branches.map(function (b) { return b.city; }).filter(Boolean);
    var uniqueCities = Array.from(new Set(cities)).sort();
    var html = '<div class="poster-section-head" style="flex-wrap:wrap"><h3>全台影城分店</h3>' +
      '<select id="cinemaCitySelect" class="poster-btn" style="padding:6px 12px; border-radius:8px; font-weight:normal; background:#171d29; color:#fff;">' +
        '<option value="">所有縣市</option>' + uniqueCities.map(function (c) { return '<option value="' + esc(c) + '" ' + (cinemaCityFilter === c ? 'selected' : '') + '>' + esc(c) + '</option>'; }).join('') + '</select></div>';

    var filtered = branches;
    if (cinemaCityFilter) filtered = branches.filter(function (b) { return b.city === cinemaCityFilter; });
    if (searchText) { var q = searchText.toLowerCase(); filtered = filtered.filter(function (b) { return (b.name + ' ' + (b.city||'')).toLowerCase().indexOf(q) !== -1; }); }
    
    var grouped = {}; filtered.forEach(function (b) { var c = b.city || '其他'; if (!grouped[c]) grouped[c] = []; grouped[c].push(b); });
    var keys = Object.keys(grouped).sort();
    if (!keys.length) return html + '<p class="poster-empty">找不到影城分店。</p>';

    html += '<div style="display:flex;flex-direction:column;gap:20px;margin-top:10px">';
    keys.forEach(function (city) {
      html += '<div><h4 style="margin:0 0 10px 0;color:var(--accent);font-size:15px;">📍 ' + esc(city) + '</h4><div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:10px;">';
      grouped[city].sort(function(a,b){return a.name.localeCompare(b.name);}).forEach(function (br) {
        var cinema = cinemas.find(function (c) { return c.id === br.cinemaId; });
        var reportCount = reports.filter(function (r) { return r.branchId === br.id; }).length;
        html += '<div style="padding:12px;border:1px solid rgba(255,255,255,.1);border-radius:12px;background:rgba(255,255,255,.02);cursor:pointer;" data-action="go-cinema" data-id="' + esc(br.id) + '">' +
          '<strong style="color:#fff;font-size:14px;display:block;margin-bottom:4px">' + esc(br.name) + '</strong><small style="color:var(--text-muted);display:block;margin-bottom:8px">' + esc(cinema ? cinema.name : '未知影城') + '</small>' +
          '<div style="display:flex;justify-content:space-between;align-items:center"><span style="font-size:12px;color:var(--text-muted)">共 ' + reportCount + ' 筆回報</span><span style="color:var(--accent);font-size:12px;">查看特典 ❯</span></div></div>';
      });
      html += '</div></div>';
    });
    return html + '</div>';
  }

  function renderCinemaDetail() {
    var br = branches.find(function(b){ return b.id === currentCinemaId; });
    if (!br) return '<p class="poster-empty">找不到該影城。</p>';
    var cinema = cinemas.find(function(c){ return c.id === br.cinemaId; });
    var myReports = reports.filter(function(r){ return r.branchId === br.id; });
    var relatedBonuses = myReports.map(function(r){ return { report: r, bonus: bonuses.find(function(x){ return x.id === r.bonusId; }) }; }).filter(function(x){ return x.bonus; });

    var html = '<div class="poster-section-head"><h3>' + esc(br.name) + '</h3><span style="color:var(--accent)">' + esc(cinema ? cinema.name : '') + ' · ' + esc(br.city) + '</span></div>';
    html += '<div class="poster-toolbar" style="margin-bottom:20px;"><button class="poster-btn primary" style="width:100%;padding:14px;font-size:16px;" data-action="report-here">＋ 回報此影城特典</button></div>';
    html += '<div class="poster-section-head"><h3>目前特典狀態</h3><span>共 ' + relatedBonuses.length + ' 筆</span></div>';

    if (!relatedBonuses.length) {
      return html + '<div style="padding:40px 20px; text-align:center; border:1px dashed rgba(255,255,255,.15); border-radius:16px; margin-top:10px;">' +
        '<p class="poster-muted" style="font-size:15px; margin-bottom:16px;">這間影城目前有 0 筆特典回報</p><button class="poster-btn primary" style="font-size:15px; padding:10px 24px;" data-action="report-here">成為第一個回報的人</button></div>';
    }

    html += '<div class="poster-report-list">';
    relatedBonuses.sort(function(a,b){ return new Date(b.report.createdAt) - new Date(a.report.createdAt); }).forEach(function(item){
      var b = item.bonus, r = item.report, m = movies.find(function(x){ return x.id === b.movieId; });
      var isExpired = (Date.now() - new Date(r.createdAt).getTime()) > 24*60*60*1000;
      var statusCls = isExpired ? 'unknown' : (r.stockStatus === '尚有庫存' ? 'available' : r.stockStatus === '已兌換完畢' ? 'soldout' : 'unknown');
      var statusTxt = isExpired ? '資訊已過期' : r.stockStatus;
      var delBtn = canDelete(r, 'reporterUid') ? '<button type="button" class="poster-btn danger" data-del="stock_reports" data-id="' + esc(r.id) + '" title="刪除">🗑</button>' : '';
      html += '<article style="display:flex;align-items:flex-start;gap:12px; padding:16px; margin-bottom:10px; background:rgba(255,255,255,.02); border:1px solid rgba(255,255,255,.08); border-radius:12px;">' +
        '<div style="flex:1"><strong style="color:#fff;font-size:15px;display:block;margin-bottom:4px">' + esc(m ? m.title : '未知電影') + ' - ' + esc(b.title) + '</strong>' +
        '<small style="color:var(--text-muted);display:block;margin-bottom:8px">回報時間：' + esc(dateText(r.createdAt)) + (r.note ? ' · ' + esc(r.note) : '') + '</small></div>' +
        '<div style="display:flex;flex-direction:column;align-items:flex-end;gap:8px;"><span class="poster-status ' + statusCls + '">' + esc(statusTxt) + '</span>' + delBtn + '</div></article>';
    });
    return html + '</div>';
  }

  function renderReports() {
    var list = reports.slice().sort(function (a,b) { return new Date(b.createdAt) - new Date(a.createdAt); }).slice(0, 100);
    return '<div class="poster-section-head"><h3>最新庫存回報</h3><span>即時顯示</span></div><div class="poster-report-list">' +
      (list.length ? list.map(function (r) {
        var b = bonuses.find(function (x) { return x.id === r.bonusId; }); var br = branches.find(function (x) { return x.id === r.branchId; }); var m = b && movies.find(function (x) { return x.id === b.movieId; });
        var delBtn = canDelete(r, 'reporterUid') ? '<button type="button" class="poster-btn danger" data-del="stock_reports" data-id="' + esc(r.id) + '" title="刪除回報">🗑</button>' : '';
        return '<article style="display:flex;align-items:center;gap:10px"><div style="flex:1"><strong>' + esc(m ? m.title : '電影') + ' · ' + esc(b ? b.title : '特典') + '</strong><small>' + esc(br ? br.name : '分店') + ' · ' + esc(dateText(r.createdAt)) + '</small></div><span class="poster-status ' + (r.stockStatus === '尚有庫存' ? 'available' : 'soldout') + '">' + esc(r.stockStatus) + '</span>' + delBtn + '</article>';
      }).join('') : '<p class="poster-empty">目前還沒有任何回報。</p>') + '</div>';
  }

  function renderMine() {
    if (!currentUser) return '<p class="poster-empty">請先登入。</p>';
    var all = [];
    mySubs.movies.forEach(function (m) { all.push({ type: '電影', title: m.title + (m.status === 'pending' ? ' (待審核)' : ''), status: m.status, at: m.createdAt, id: m.id, collection: 'movies', owner: 'createdBy', raw: m }); });
    mySubs.bonuses.forEach(function (b) { all.push({ type: '特典', title: b.title, status: b.status, at: b.createdAt, id: b.id, collection: 'bonuses', owner: 'createdBy', raw: b }); });
    mySubs.stock_reports.forEach(function (r) { all.push({ type: '庫存回報', title: r.stockStatus + (r.note ? '（' + r.note + '）' : ''), status: r.status, at: r.createdAt, id: r.id, collection: 'stock_reports', owner: 'reporterUid', raw: r }); });
    all.sort(function (a, b) { return new Date(b.at) - new Date(a.at); });
    return '<div class="poster-section-head"><h3>我的提交</h3><span>' + all.length + ' 筆</span></div><div class="poster-report-list">' +
      (all.length ? all.map(function (x) {
        var delBtn = canDelete(x.raw, x.owner) ? '<button type="button" class="poster-btn danger" data-del="' + x.collection + '" data-id="' + esc(x.id) + '" title="刪除">🗑</button>' : '';
        var stTag = x.status === 'pending' ? '<span class="poster-status unknown">待審核</span>' : x.status === 'rejected' ? '<span class="poster-status soldout">已拒絕</span>' : '';
        return '<article style="display:flex;align-items:center;gap:10px"><div style="flex:1"><strong>' + esc(x.type) + '：' + esc(x.title) + '</strong><small>' + esc(dateText(x.at)) + '</small></div>' + stTag + delBtn + '</article>';
      }).join('') : '<p class="poster-empty">你還沒有送出任何資料。</p>') + '</div>';
  }

  function renderAdmin() {
    if (!isAdmin()) return '<p class="poster-empty">此頁面僅限管理員使用。</p>';
    
    var pendingMovies = movies.filter(function(m){ return m.status === 'pending'; });
    var pendingHtml = pendingMovies.map(function(m) {
      return '<article style="display:flex;align-items:center;gap:10px; padding:12px; border:1px solid rgba(255,255,255,.1); border-radius:10px; margin-bottom:8px; background:rgba(255,255,255,.02)">' +
        '<div style="flex:1"><strong>' + esc(m.title) + '</strong><small style="color:var(--text-muted);display:block;margin-top:4px">由 ' + esc(String(m.createdBy || '未知').slice(0,6)) + '... 建立</small></div>' +
        '<button class="poster-btn primary" data-review="approve" data-col="movies" data-id="' + esc(m.id) + '">通過</button>' +
        '<button class="poster-btn danger" data-review="reject" data-col="movies" data-id="' + esc(m.id) + '">拒絕</button>' +
      '</article>';
    }).join('');

    var importBtn = '<div style="padding:16px; background:rgba(0,229,255,.05); border:1px solid var(--accent); border-radius:14px; margin-bottom:16px;">' +
      '<h4 style="color:var(--accent); margin:0 0 8px 0;">🚀 快速初始化</h4>' +
      '<button id="importCinemasBtn" class="poster-btn primary" style="width:100%; font-size:16px; padding:12px; margin-top:8px;">一鍵匯入全台影城</button></div>';

    return '<div class="poster-section-head"><h3>管理後台</h3></div>' + 
      '<div style="padding:16px; background:rgba(255,255,255,.02); border:1px solid rgba(255,255,255,.08); border-radius:14px; margin-bottom:16px;">' +
      '<h4 style="color:#fff; margin:0 0 12px 0;">⏳ 待審核電影 (' + pendingMovies.length + ')</h4>' +
      (pendingMovies.length ? pendingHtml : '<p class="poster-empty">目前沒有待審核的電影。</p>') +
      '</div>' +
      importBtn +
      '<div style="padding:16px; background:rgba(255,255,255,.02); border:1px solid rgba(255,255,255,.08); border-radius:14px;">' +
      '<h4 style="color:#fff; margin:0 0 8px 0;">🛡️ 黑名單管理</h4>' +
      '<p style="font-size:13px; color:var(--text-muted);">若發現惡意使用者，請至 Firebase Console 的 <code>users</code> 集合，將 <code>status</code> 設為 <code>banned</code>。</p></div>';
  }

  function render() {
    var app = $('posterApp'); if (!app) return;
    if (activeTab === 'cinema-detail') app.innerHTML = header() + '<section class="poster-content">' + renderCinemaDetail() + '</section>';
    else {
      var body = activeTab === 'movies' ? renderMovies() : activeTab === 'bonuses' ? renderBonuses() : activeTab === 'cinemas' ? renderCinemas() : activeTab === 'reports' ? renderReports() : activeTab === 'mine' ? renderMine() : renderAdmin();
      app.innerHTML = header() + '<section class="poster-content">' + body + '</section>';
    }

    var input = $('posterSearch');
    if (input) input.addEventListener('input', function () { searchText = input.value; var pos = input.selectionStart; render(); var next = $('posterSearch'); if (next) { next.focus(); try { next.setSelectionRange(pos, pos); } catch (e) {} } });
    var citySelect = $('cinemaCitySelect');
    if (citySelect) citySelect.addEventListener('change', function () { cinemaCityFilter = this.value; render(); });

    app.querySelectorAll('[data-tab]').forEach(function (b) {
      b.addEventListener('click', function () { activeTab = b.dataset.tab; history.replaceState(null, '', '#poster'); render(); });
    });
    
    app.querySelectorAll('[data-action]').forEach(function (b) {
      b.addEventListener('click', function (e) {
        var act = b.dataset.action;
        if (act === 'add-movie') showMovieForm();
        else if (act === 'movie') showMovieDetail(b.dataset.id);
        else if (act === 'report') showReportForm(b.dataset.id);
        else if (act === 'go-cinema') { e.preventDefault(); e.stopPropagation(); window.location.hash = '#poster/cinema/' + b.dataset.id; }
        else if (act === 'report-here') showReportForm(null, currentCinemaId);
      });
    });

    // 使用 setDoc + merge 取代 updateDoc
    app.querySelectorAll('[data-review]').forEach(function (b) {
      b.addEventListener('click', async function() {
        var status = b.dataset.review === 'approve' ? 'published' : 'rejected';
        try {
          await set(b.dataset.col, b.dataset.id, { status: status }, { merge: true });
          notify('✅ 審核完成');
          refreshData(true);
        } catch(e) { notify('審核失敗：' + e.message); }
      });
    });
    
    app.querySelectorAll('[data-del]').forEach(function (b) {
      b.addEventListener('click', function (e) { e.stopPropagation(); askDelete(b.dataset.del, b.dataset.id); });
    });
    
    var impBtn = $('importCinemasBtn');
    if (impBtn) impBtn.addEventListener('click', importDefaultCinemas);
  }

  async function importDefaultCinemas() {
    if (!isAdmin()) return;
    if (!confirm('確定要匯入全台預設影城資料嗎？')) return;
    var btn = $('importCinemasBtn'); if (btn) { btn.disabled = true; btn.textContent = '匯入中...'; }
    notify('開始匯入影城資料...', 5000);
    try {
      var cinemaMap = {}; 
      for (var city in DEFAULT_CINEMAS) {
        var cid = uid();
        await set('cinemas', cid, { name: city + '在地影城', status: 'published', createdAt: stamp(), createdBy: currentUser.uid });
        cinemaMap[city] = cid;
      }
      var count = 0;
      for (var cityName in DEFAULT_CINEMAS) {
        var cid2 = cinemaMap[cityName];
        for (var i = 0; i < DEFAULT_CINEMAS[cityName].length; i++) {
          await set('branches', uid(), { cinemaId: cid2, name: DEFAULT_CINEMAS[cityName][i], city: cityName, address: '', status: 'published', createdAt: stamp(), createdBy: currentUser.uid });
          count++;
        }
      }
      notify('🎉 成功匯入 ' + count + ' 間分店！', 6000); await refreshData(true); activeTab = 'cinemas'; render();
    } catch (e) { notify('匯入失敗：' + (e.code || e.message), 6000); if (btn) { btn.disabled = false; btn.textContent = '一鍵匯入全台影城'; } }
  }

  // 連帶刪除時，別人建立的資料（非管理員無權限刪除）會被略過，不讓整個流程中斷
  async function deleteQuiet(name, id) {
    try { await dbAPI.deleteDoc(doc(name, id)); return true; } catch (e) { return false; }
  }

  async function askDelete(collection, id) {
    if (!currentUser) { notify('請先登入'); return; }
    var warning = '確定要刪除這筆資料嗎？此操作無法復原。';
    if (collection === 'movies') warning = '⚠️ 刪除電影將會「一併刪除」底下所有相關的特典與回報紀錄！確定要刪除嗎？';
    if (collection === 'bonuses') warning = '⚠️ 刪除特典將會「一併刪除」該特典的所有回報紀錄！確定要刪除嗎？';
    if (!confirm(warning)) return;
    try {
      var skipped = 0;
      if (collection === 'movies') {
        var bSnap = await dbAPI.getDocs(dbAPI.query(col('bonuses'), dbAPI.where('movieId', '==', id)));
        for (var bDoc of bSnap.docs) {
          var rSnap = await dbAPI.getDocs(dbAPI.query(col('stock_reports'), dbAPI.where('bonusId', '==', bDoc.id)));
          for (var rDoc of rSnap.docs) { if (!(await deleteQuiet('stock_reports', rDoc.id))) skipped++; }
          if (!(await deleteQuiet('bonuses', bDoc.id))) skipped++;
        }
      }
      if (collection === 'bonuses') {
        var rSnap2 = await dbAPI.getDocs(dbAPI.query(col('stock_reports'), dbAPI.where('bonusId', '==', id)));
        for (var rDoc2 of rSnap2.docs) { if (!(await deleteQuiet('stock_reports', rDoc2.id))) skipped++; }
      }
      await dbAPI.deleteDoc(doc(collection, id));
      notify(skipped ? '✅ 已刪除；另有 ' + skipped + ' 筆他人建立的資料無權限刪除，已保留' : '✅ 已刪除相關資料', skipped ? 6000 : 3500);
      refreshData(true);
    } catch (e) { notify('刪除失敗：' + (e.code || e.message), 6000); }
  }

  function modal(content) {
    var old = $('posterModal'); if (old) old.remove();
    var el = document.createElement('div'); el.id = 'posterModal'; el.className = 'poster-modal';
    el.innerHTML = '<div class="poster-modal-box"><button type="button" class="poster-modal-close" aria-label="關閉">✕</button>' + content + '</div>';
    document.body.appendChild(el);
    el.querySelector('.poster-modal-close').addEventListener('click', function () { el.remove(); });
    el.addEventListener('click', function (e) { if (e.target === el) el.remove(); });
    return el;
  }

  // 對外入口：先確認登入，再過管理員功能開關（停用時跳出彈窗、有提示時先讓使用者確認）
  function showMovieForm() {
    if (!currentUser) { notify('請先登入'); return; }
    gatePoster().then(function (ok) { if (ok) openMovieForm(); });
  }

  function openMovieForm() {
    var isAdm = isAdmin();
    var desc = isAdm ? '您是新管理員，新增的電影將直接公開。' : '為了防止垃圾廣告，新電影會先進入「待審核」狀態，審核通過後才會公開。';
    
    var el = modal('<h3>提交電影與特典資料</h3><p class="poster-muted" style="color:#ffb020">🛡️ ' + desc + '</p>' +
      '<form id="newMovieForm" class="poster-form">' +
        '<h4>電影資料</h4><label>電影名稱<input name="title" required maxlength="100"></label><label>海報圖片網址（需為 https:// 開頭）<input name="posterUrl" type="url"></label>' +
        '<h4>第一項特典 (選填)</h4><label>特典名稱<input name="bonusTitle" maxlength="50"></label><label>類型<select name="type"><option>入場特典</option><option>海報</option><option>其他</option></select></label>' +
        '<button class="poster-btn primary" type="submit">送出</button></form>');
        
    el.querySelector('form').addEventListener('submit', async function (e) {
      e.preventDefault(); if (busy) return;
      var f = new FormData(e.target), movieId = uid(), bonusTitle = String(f.get('bonusTitle') || '').trim();
      var rawPoster = String(f.get('posterUrl') || '').trim();
      if (rawPoster && !safeUrl(rawPoster)) { notify('海報網址必須是 http:// 或 https:// 開頭'); return; }
      busy = true;
      var initialStatus = isAdm ? 'published' : 'pending';

      try {
        await set('movies', movieId, {
          title: String(f.get('title')).trim(), posterUrl: rawPoster,
          status: initialStatus, createdBy: currentUser.uid, createdAt: stamp() 
        });
        if (bonusTitle) {
          await set('bonuses', uid(), { movieId: movieId, title: bonusTitle, type: String(f.get('type') || '其他'), status: 'published', createdBy: currentUser.uid, createdAt: stamp() });
        }
        el.remove(); notify(isAdm ? '✅ 已發佈！' : '✅ 已送出，等待管理員審核！', 4000); await refreshData(true);
      } catch (err) { notify('失敗：' + (err.code || err.message)); }
      finally { busy = false; }
    });
  }

  function showMovieDetail(movieId) {
    var m = movies.find(function (x) { return x.id === movieId; }); if (!m) return;
    var bs = bonuses.filter(function (b) { return b.movieId === movieId; });
    var pu = safeUrl(m.posterUrl);
    var html = '<div class="poster-detail">' + (pu ? '<img src="' + esc(pu) + '" alt="" referrerpolicy="no-referrer">' : '') + '<div><h3>' + esc(m.title) + '</h3><p>' + esc(m.description || '暫無介紹') + '</p></div></div>' +
      '<h4>相關特典</h4><div class="poster-bonus-grid">' + (bs.length ? bs.map(bonusCard).join('') : '<p class="poster-empty">無特典。</p>') + '</div>';
    var el = modal(html);
    el.querySelectorAll('[data-action="report"]').forEach(function (b) { b.addEventListener('click', function () { el.remove(); showReportForm(b.dataset.id); }); });
  }

  function showReportForm(bonusId, presetBranchId) {
    if (!currentUser) { notify('請先登入'); return; }
    if (!checkCooldown()) return;
    if (!movies.length) { notify('目前沒有電影資料可供回報'); return; }
    if (!branches.length) { notify('目前沒有影城分店'); return; }
    gatePoster().then(function (ok) { if (ok) openReportForm(bonusId, presetBranchId); });
  }

  function openReportForm(bonusId, presetBranchId) {
    var movieOpts = movies.map(function (m) { return '<option value="' + esc(m.id) + '">' + esc(m.title) + '</option>'; }).join('');
    var branchOpts = branches.map(function (br) { 
      var c = cinemas.find(function(x){return x.id===br.cinemaId;});
      return '<option value="' + esc(br.id) + '" ' + (br.id === presetBranchId ? 'selected' : '') + '>' + esc(br.city + ' · ' + (c?c.name:'') + br.name) + '</option>'; 
    }).join('');

    var el = modal('<h3>回報特典庫存</h3><form id="stockForm" class="poster-form">' +
        '<label>1. 選擇電影<select id="formMovieSelect" name="movieId" required>' + movieOpts + '</select></label>' +
        '<label>2. 選擇特典<select id="formBonusSelect" name="bonusId" required></select></label>' +
        '<div id="newBonusWrap" style="display:none; padding-left:10px; border-left:2px solid var(--accent); margin-top:8px;">' +
          '<label>輸入新特典名稱<input id="newBonusTitle" name="newBonusTitle" maxlength="50" placeholder="例如：首週入場特典海報"></label></div>' +
        '<label>3. 影城分店<select name="branchId" required>' + branchOpts + '</select></label>' +
        '<label>4. 目前狀態<select name="stockStatus"><option>尚有庫存</option><option>已兌換完畢</option></select></label>' +
        '<label>備註 (選填)<textarea name="note" maxlength="200" placeholder="例如：需要買全票"></textarea></label>' +
        '<button class="poster-btn primary" type="submit">送出回報</button></form>');

    var movieSelect = el.querySelector('#formMovieSelect'), bonusSelect = el.querySelector('#formBonusSelect'), newBonusWrap = el.querySelector('#newBonusWrap'), newBonusTitle = el.querySelector('#newBonusTitle');

    function updateBonusOptions() {
      var selectedMovieId = movieSelect.value;
      var relatedBonuses = bonuses.filter(function(b) { return b.movieId === selectedMovieId; });
      var opts = relatedBonuses.map(function(b) { return '<option value="' + esc(b.id) + '">' + esc(b.title) + '</option>'; }).join('');
      opts += '<option value="NEW">＋ 手動輸入新特典...</option>';
      bonusSelect.innerHTML = opts;
      
      if (bonusId && relatedBonuses.some(function(b){return b.id === bonusId;})) { bonusSelect.value = bonusId; newBonusWrap.style.display = 'none'; newBonusTitle.required = false; }
      else if (relatedBonuses.length === 0) { bonusSelect.value = 'NEW'; newBonusWrap.style.display = 'block'; newBonusTitle.required = true; }
      else { newBonusWrap.style.display = 'none'; newBonusTitle.required = false; }
    }

    movieSelect.addEventListener('change', updateBonusOptions);
    bonusSelect.addEventListener('change', function() {
      if (this.value === 'NEW') { newBonusWrap.style.display = 'block'; newBonusTitle.required = true; setTimeout(function(){ newBonusTitle.focus(); }, 100); }
      else { newBonusWrap.style.display = 'none'; newBonusTitle.required = false; }
    });

    if (bonusId) { var targetBonus = bonuses.find(function(b){return b.id === bonusId;}); if (targetBonus) movieSelect.value = targetBonus.movieId; }
    updateBonusOptions();

    el.querySelector('form').addEventListener('submit', async function (e) {
      e.preventDefault(); var f = new FormData(e.target), finalBonusId = f.get('bonusId'), isNew = (finalBonusId === 'NEW'), movieId = f.get('movieId'), newName = String(f.get('newBonusTitle')).trim();
      if (isNew && !newName) { notify('請輸入新特典的名稱！'); return; }

      if (isNew) {
        var related = bonuses.filter(function(b){ return b.movieId === movieId; });
        var similar = related.find(function(b){ return b.title === newName || b.title.indexOf(newName) !== -1 || newName.indexOf(b.title) !== -1; });
        if (similar && !confirm('系統發現已有相似的特典「' + similar.title + '」，您確定要建立一個全新的「' + newName + '」嗎？')) return;
      }

      var submitBtn = el.querySelector('button[type="submit"]'); submitBtn.disabled = true; submitBtn.textContent = '送出中...';
      try {
        if (isNew) {
          finalBonusId = uid();
          await set('bonuses', finalBonusId, { movieId: movieId, title: newName, type: '其他', status: 'published', createdBy: currentUser.uid, createdAt: stamp() });
        }
        await set('stock_reports', uid(), {
          bonusId: finalBonusId, branchId: String(f.get('branchId')), stockStatus: String(f.get('stockStatus')), note: String(f.get('note') || '').trim(),
          status: 'approved', reporterUid: currentUser.uid, createdAt: stamp()
        });
        setCooldown(); el.remove(); notify('✅ 回報成功！已自動公開。', 5000); await refreshData(true);
      } catch (err) { notify('回報失敗：' + (err.code || err.message), 6000); submitBtn.disabled = false; submitBtn.textContent = '送出回報'; }
    });
  }

  function start() {
    authAPI = window.firebaseAuth; dbAPI = window.firebaseDB;
    if (authAPI && authAPI.onAuthStateChanged) { authAPI.onAuthStateChanged(authAPI.auth, function (user) { currentUser = user || null; if (location.hash.indexOf('#poster') === 0) refreshData(true); }); }
    window.addEventListener('hashchange', showPosterRoute); showPosterRoute();
    if (window.firebaseAuth && window.firebaseDB) refreshData(true);
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();
