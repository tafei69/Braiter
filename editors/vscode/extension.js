const vscode = require("vscode");
const { execFile, spawn } = require("child_process");

class BraiterLspClient {
  constructor(diagnostics) {
    this.diagnostics = diagnostics;
    this.proc = null;
    this.buf = Buffer.alloc(0);
    this.nextId = 1;
    this.pending = new Map();
    this.ready = false;
  }

  start() {
    if (this.proc) return;
    try {
      this.proc = spawn("braiter", ["lsp"], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    } catch (_) {
      this.proc = null;
      return;
    }
    this.proc.on("error", () => {
      this.proc = null;
      this.ready = false;
    });
    this.proc.on("exit", () => {
      this.proc = null;
      this.ready = false;
    });
    this.proc.stdout.on("data", (chunk) => this._onData(chunk));
    this.request("initialize", { capabilities: {} }).then(() => {
      this.ready = true;
      this.notify("initialized", {});
      for (const doc of vscode.workspace.textDocuments) {
        if (doc.languageId === "braiter") {
          this.notify("textDocument/didOpen", {
            textDocument: {
              uri: doc.uri.toString(),
              languageId: "braiter",
              version: doc.version,
              text: doc.getText(),
            },
          });
        }
      }
    }).catch(() => {});
  }

  stop() {
    if (!this.proc) return;
    try {
      this.proc.kill();
    } catch (_) {}
    this.proc = null;
    this.ready = false;
  }

  _send(obj) {
    if (!this.proc || !this.proc.stdin.writable) return;
    const body = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii");
    this.proc.stdin.write(Buffer.concat([header, body]));
  }

  notify(method, params) {
    this._send({ jsonrpc: "2.0", method, params });
  }

  request(method, params) {
    if (!this.proc) return Promise.resolve(null);
    const id = this.nextId++;
    return new Promise((resolve) => {
      this.pending.set(id, resolve);
      this._send({ jsonrpc: "2.0", id, method, params });
    });
  }

  _onData(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    while (true) {
      const sep = this.buf.indexOf("\r\n\r\n");
      if (sep === -1) break;
      const head = this.buf.slice(0, sep).toString("ascii");
      const m = /Content-Length:\s*(\d+)/i.exec(head);
      if (!m) { this.buf = this.buf.slice(sep + 4); continue; }
      const len = parseInt(m[1], 10);
      if (this.buf.length < sep + 4 + len) break;
      const jsonStr = this.buf.slice(sep + 4, sep + 4 + len).toString("utf8");
      this.buf = this.buf.slice(sep + 4 + len);
      try {
        const msg = JSON.parse(jsonStr);
        if (msg.id !== undefined && this.pending.has(msg.id)) {
          const cb = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          cb(msg.result);
        } else if (msg.method === "textDocument/publishDiagnostics" && msg.params) {
          const uri = vscode.Uri.parse(msg.params.uri);
          const list = (msg.params.diagnostics || []).map((d) => {
            const r = new vscode.Range(d.range.start.line, d.range.start.character, d.range.end.line, d.range.end.character);
            const sev = d.severity === 2 ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Error;
            return new vscode.Diagnostic(r, d.message, sev);
          });
          this.diagnostics.set(uri, list);
        }
      } catch (_) {}
    }
  }
}

const ERROR_RE = /(Lex|Parse|Type\/Safety) error at (\d+):(\d+): (.+)/;

let sharedTerminal = null;

function getBraiterTerminal() {
  if (!sharedTerminal || sharedTerminal.exitStatus !== undefined) {
    sharedTerminal = vscode.window.createTerminal("Braiter");
  }
  return sharedTerminal;
}

function runCheck(document, diagnostics) {
  if (!document || document.languageId !== "braiter" || document.isUntitled) {
    return;
  }
  execFile(
    "braiter",
    ["check", document.fileName],
    { windowsHide: true },
    (error, stdout, stderr) => {
      if (!error) {
        diagnostics.delete(document.uri);
        return;
      }
      const output = `${stderr || ""}\n${stdout || ""}`;
      const items = [];
      for (const line of output.split(/\r?\n/)) {
        const match = ERROR_RE.exec(line);
        if (match) {
          const lineIdx = Math.max(0, parseInt(match[2], 10) - 1);
          const colIdx = Math.max(0, parseInt(match[3], 10) - 1);
          const message = match[4];
          const range = new vscode.Range(lineIdx, colIdx, lineIdx, colIdx + 1);
          items.push(
            new vscode.Diagnostic(
              range,
              message,
              vscode.DiagnosticSeverity.Error
            )
          );
        }
      }
      if (items.length === 0 && output.trim()) {
        items.push(
          new vscode.Diagnostic(
            new vscode.Range(0, 0, 0, 1),
            output.trim(),
            vscode.DiagnosticSeverity.Error
          )
        );
      }
      diagnostics.set(document.uri, items);
    }
  );
}

async function saveAndSend(subcommand) {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.languageId !== "braiter") {
    vscode.window.showWarningMessage("請先開啟一個 .bag 檔案。");
    return;
  }
  if (editor.document.isDirty) {
    await editor.document.save();
  }
  const term = getBraiterTerminal();
  term.show(true);
  term.sendText(`braiter ${subcommand} "${editor.document.fileName}"`);
}

function makeCompletion(label, kind, detail, insertText) {
  const item = new vscode.CompletionItem(label, kind);
  item.detail = detail;
  if (insertText) {
    item.insertText = new vscode.SnippetString(insertText);
  }
  return item;
}

const MEMBER_COMPLETIONS = [
  makeCompletion("NaN", vscode.CompletionItemKind.Property, "檢查數值是否為非數字（例如 if temp.NaN）", "NaN"),
  makeCompletion("add", vscode.CompletionItemKind.Method, "加入元素到 list 尾端", "add(${1:value})"),
  makeCompletion("pop", vscode.CompletionItemKind.Method, "移除並回傳 list 最後一個元素", "pop()"),
  makeCompletion("clear", vscode.CompletionItemKind.Method, "清空 list", "clear()"),
  makeCompletion("length", vscode.CompletionItemKind.Method, "取得 list / map / text 長度", "length()"),
  makeCompletion("has", vscode.CompletionItemKind.Method, "檢查 map 是否包含指定鍵", "has(${1:\"key\"})"),
  makeCompletion("keys", vscode.CompletionItemKind.Method, "回傳 map 所有鍵名列表（已排序）", "keys()"),
  makeCompletion("remove", vscode.CompletionItemKind.Method, "移除 map 指定鍵", "remove(${1:\"key\"})"),
  makeCompletion("upper", vscode.CompletionItemKind.Method, "將文字轉為大寫", "upper()"),
  makeCompletion("lower", vscode.CompletionItemKind.Method, "將文字轉為小寫", "lower()"),
  makeCompletion("trim", vscode.CompletionItemKind.Method, "去除文字前後空白", "trim()"),
  makeCompletion("replace", vscode.CompletionItemKind.Method, "取代文字中的子字串", "replace(${1:\"old\"}, ${2:\"new\"})"),
  makeCompletion("contains", vscode.CompletionItemKind.Method, "檢查 list 或 text 是否包含指定內容", "contains(${1:target})"),
  makeCompletion("startsWith", vscode.CompletionItemKind.Method, "檢查文字開頭", "startsWith(${1:\"prefix\"})"),
  makeCompletion("endsWith", vscode.CompletionItemKind.Method, "檢查文字結尾", "endsWith(${1:\"suffix\"})"),
  makeCompletion("upgrade", vscode.CompletionItemKind.Method, "嘗試將 weak 弱參考升級為強參考（已釋放則回傳 null）", "upgrade()"),
  makeCompletion("send", vscode.CompletionItemKind.Method, "送出資料到 Channel 或 WebSocket", "send(${1:value})"),
  makeCompletion("recv", vscode.CompletionItemKind.Method, "阻塞接收 Channel 或 WebSocket 資料", "recv()"),
  makeCompletion("tryRecv", vscode.CompletionItemKind.Method, "非阻塞接收 Channel 資料", "tryRecv()"),
  makeCompletion("update", vscode.CompletionItemKind.Method, "以閉包原子更新 Mutex<T> 內部數值", "update(x => ${1:x + 1})"),
];

const TYPE_COMPLETIONS = [
  makeCompletion("num", vscode.CompletionItemKind.TypeParameter, "數值型別（雙精度浮點，亦涵蓋整數）"),
  makeCompletion("int", vscode.CompletionItemKind.TypeParameter, "64 位元整數型別"),
  makeCompletion("text", vscode.CompletionItemKind.TypeParameter, "UTF-8 字串型別"),
  makeCompletion("bool", vscode.CompletionItemKind.TypeParameter, "布林型別（true / false）"),
  makeCompletion("any", vscode.CompletionItemKind.TypeParameter, "任意型別（未標註型別時預設為 any）"),
  makeCompletion("Task", vscode.CompletionItemKind.TypeParameter, "非同步任務型別 Task<T>（搭配 async / spawn / await）"),
  makeCompletion("Channel", vscode.CompletionItemKind.TypeParameter, "執行緒安全通道型別 Channel<T>"),
  makeCompletion("Mutex", vscode.CompletionItemKind.TypeParameter, "執行緒安全互斥鎖型別 Mutex<T>"),
  makeCompletion("weak", vscode.CompletionItemKind.TypeParameter, "弱參考型別 weak T（打破循環參考）"),
];

const DOCTYPE_COMPLETIONS = [
  makeCompletion("!DOCTYPE app.windows>", vscode.CompletionItemKind.Snippet, "Windows 原生程式目標", "!DOCTYPE app.windows>"),
  makeCompletion("!DOCTYPE web>", vscode.CompletionItemKind.Snippet, "網頁前端（HTML/JS/CSS）目標", "!DOCTYPE web>"),
  makeCompletion("!DOCTYPE script>", vscode.CompletionItemKind.Snippet, "原生 HTTP 網頁後端目標", "!DOCTYPE script>"),
  makeCompletion("!DOCTYPE app.linux>", vscode.CompletionItemKind.Snippet, "Linux 原生程式目標（預留）", "!DOCTYPE app.linux>"),
];

const GENERAL_COMPLETIONS = [
  makeCompletion("var", vscode.CompletionItemKind.Keyword, "宣告可變變數（未寫型別預設 any）", "var ${1:name}:${2|num,text,bool,int,any|} = ${3:value}"),
  makeCompletion("const", vscode.CompletionItemKind.Keyword, "宣告不可變常數", "const ${1:NAME}:${2|num,text,bool|} = ${3:value}"),
  makeCompletion("list", vscode.CompletionItemKind.Keyword, "宣告動態列表", "list ${1:items}:${2|num,text,bool|} = [${3:}]"),
  makeCompletion("map", vscode.CompletionItemKind.Keyword, "宣告字典（文字鍵 → 數值）", "map ${1:dict}:${2|num,any|} = { \"${3:key}\": ${4:0} }"),
  makeCompletion("type", vscode.CompletionItemKind.Keyword, "宣告自訂結構體", "type ${1:Point} {\n\t${2:x}: num,\n\t${3:y}: num\n}"),
  makeCompletion("enum", vscode.CompletionItemKind.Keyword, "宣告代數列舉（支援泛型與窮舉 match 解構）", "enum ${1:Shape} {\n\t${2:Circle(r: num)}\n\t${3:Point}\n}"),
  makeCompletion("match", vscode.CompletionItemKind.Keyword, "模式匹配", "match ${1:val} {\n\t${2:1} {\n\t\t$0\n\t}\n\telse {\n\t\t\n\t}\n}"),
  makeCompletion("func", vscode.CompletionItemKind.Keyword, "宣告函式", "func ${1:name}(${2:a:num, b:num}):${3:num} {\n\treturn ${4:a + b}\n}"),
  makeCompletion("if", vscode.CompletionItemKind.Keyword, "條件判斷", "if ${1:cond} {\n\t$0\n}"),
  makeCompletion("else", vscode.CompletionItemKind.Keyword, "否則分支"),
  makeCompletion("for", vscode.CompletionItemKind.Keyword, "範圍迴圈：for x in 起點, 終點, 間隔", "for ${1:i} in ${2:1}, ${3:10}, ${4:1}:\n\t$0"),
  makeCompletion("loop", vscode.CompletionItemKind.Keyword, "無限迴圈（搭配 break 跳出）", "loop:\n\t$0"),
  makeCompletion("while", vscode.CompletionItemKind.Keyword, "條件迴圈", "while ${1:cond}:\n\t$0"),
  makeCompletion("return", vscode.CompletionItemKind.Keyword, "回傳函式或路由結果"),
  makeCompletion("break", vscode.CompletionItemKind.Keyword, "跳出目前迴圈"),
  makeCompletion("continue", vscode.CompletionItemKind.Keyword, "跳至下一輪迴圈"),
  makeCompletion("print", vscode.CompletionItemKind.Function, "輸出文字（支援 {expr} 插值）", "print(\"${1:你好}\")"),
  makeCompletion("input", vscode.CompletionItemKind.Function, "讀取輸入並綁定變數（支援 = 與 :，如 input(type: num, bind: x)；須搭配 .NaN 防護）", "input(type: ${1|num,text|}, bind: ${2:temp})"),
  makeCompletion("random", vscode.CompletionItemKind.Function, "產生範圍隨機數", "random(${1:1}, ${2:100})"),
  makeCompletion("get", vscode.CompletionItemKind.Keyword, "宣告 script GET 路由", "get \"${1:/api/status}\" (req) {\n\treturn \"${2:ok}\"\n}"),
  makeCompletion("post", vscode.CompletionItemKind.Keyword, "宣告 script POST 路由", "post \"${1:/api/notes}\" (req):\n\treturn \"${2:created}\""),
  makeCompletion("title", vscode.CompletionItemKind.Property, "設定網頁標題", "title = \"${1:網頁標題}\""),
  makeCompletion("lang", vscode.CompletionItemKind.Property, "設定 HTML lang 屬性", "lang = \"${1:zh-TW}\""),
  makeCompletion("icon", vscode.CompletionItemKind.Property, "設定網頁 favicon", "icon = \"${1:./favicon.ico}\""),
  makeCompletion("meta", vscode.CompletionItemKind.Function, "新增 <meta> 標籤", "meta(name = \"${1:description}\", content = \"${2:說明}\")"),
  makeCompletion("css", vscode.CompletionItemKind.Property, "引入 CSS 樣式檔", "css = \"${1:./style.css}\""),
  makeCompletion("style", vscode.CompletionItemKind.Keyword, "內嵌 CSS 樣式區塊", "style{\n\t$0\n}"),
  makeCompletion("include", vscode.CompletionItemKind.Keyword, "引入局部 .bag 元件（PHP 風格）", "include \"${1:partials/nav.bag}\""),
  makeCompletion("raw", vscode.CompletionItemKind.Keyword, "直接輸出原始 HTML（不跳脫）", "raw \"${1:<strong>強調</strong>}\""),
  makeCompletion("form", vscode.CompletionItemKind.Field, "表單元素", "form(onsubmit = { ${1:submitted = true} }):\n\t$0"),
  makeCompletion("nav", vscode.CompletionItemKind.Field, "導覽列區塊", "nav:\n\t$0"),
  makeCompletion("main", vscode.CompletionItemKind.Field, "主要內容區塊", "main:\n\t$0"),
  makeCompletion("section", vscode.CompletionItemKind.Field, "章節區塊", "section.card:\n\t$0"),
  makeCompletion("header", vscode.CompletionItemKind.Field, "網頁頁首區塊", "header:\n\t$0"),
  makeCompletion("body", vscode.CompletionItemKind.Field, "網頁主體區塊", "body:\n\t$0"),
  makeCompletion("footer", vscode.CompletionItemKind.Field, "網頁頁尾區塊", "footer:\n\t$0"),
  makeCompletion("div", vscode.CompletionItemKind.Field, "容器元素", "div.${1:card}:\n\t$0"),
  makeCompletion("p", vscode.CompletionItemKind.Field, "段落文字元素", "p \"${1:內文}\""),
  makeCompletion("h1", vscode.CompletionItemKind.Field, "主標題元素", "h1 \"${1:標題}\""),
  makeCompletion("button", vscode.CompletionItemKind.Field, "按鈕元素", "button(onclick = { ${1:count += 1} }) \"${2:按鈕}\""),
  makeCompletion("onclick", vscode.CompletionItemKind.Property, "點擊事件處理", "onclick = { ${1:count += 1} }"),
  makeCompletion("script", vscode.CompletionItemKind.Keyword, "內嵌 JS / TS 程式碼區塊", "script{\n\t$0\n}"),
  makeCompletion("ext", vscode.CompletionItemKind.Keyword, "引入擴充模組（math / window / game）", "ext ${1|math,window,game|}"),
  makeCompletion("window", vscode.CompletionItemKind.Keyword, "宣告桌面 GUI 視窗（需先宣告 ext window）", "window \"${1:視窗標題}\" (${2:520} x ${3:360}):\n\theading \"${4:標題}\"\n\t$0"),
  makeCompletion("stage", vscode.CompletionItemKind.Keyword, "宣告 2D/3D 遊戲舞台（需先宣告 ext game.2d 或 ext game.3d）", "stage \"${1:遊戲標題}\" (${2:640} x ${3:420}):\n\ton start:\n\t\t\n\ton update(dt):\n\t\t\n\ton draw:\n\t\t$0"),
  makeCompletion("heading", vscode.CompletionItemKind.Function, "視窗大標題（ext window）", "heading \"${1:標題}\""),
  makeCompletion("label", vscode.CompletionItemKind.Function, "視窗文字標籤（ext window）", "label \"${1:文字}\""),
  makeCompletion("checkbox", vscode.CompletionItemKind.Function, "視窗核取方塊（ext window）", "checkbox \"${1:選項}\" (bind = ${2:flag})"),
  makeCompletion("slider", vscode.CompletionItemKind.Function, "視窗滑桿（ext window）", "slider \"${1:數值}\" (min = ${2:0}, max = ${3:100}, bind = ${4:val})"),
  makeCompletion("progress", vscode.CompletionItemKind.Function, "視窗進度條（0..100，ext window）", "progress ${1:val}"),
  makeCompletion("separator", vscode.CompletionItemKind.Function, "視窗分隔線（ext window）", "separator"),
  makeCompletion("row", vscode.CompletionItemKind.Keyword, "視窗水平排列區塊（ext window）", "row:\n\t$0"),
  makeCompletion("math", vscode.CompletionItemKind.Module, "內建數學函式與常數（fact/comb/perm/gcd/lcm/clamp/lerp/sin/cos/log/ln/PI/E/TAU）", "math."),
  makeCompletion("stat", vscode.CompletionItemKind.Module, "內建統計函式（sum/mean/median/mode/variance/stdev/min/max/range/percentile）", "stat."),
  makeCompletion("calc", vscode.CompletionItemKind.Module, "內建數值微積分（diff/diff2/integrate/root/limit）", "calc."),
  makeCompletion("sys", vscode.CompletionItemKind.Module, "內建系統資訊（sleep/env/os/cwd）", "sys."),
  makeCompletion("draw", vscode.CompletionItemKind.Module, "2D + 3D 統一繪圖介面（ext game：rect/roundRect/circle/text/box/sphere/cylinder/cone/plane/billboard/label3d）", "draw."),
  makeCompletion("camera", vscode.CompletionItemKind.Module, "3D 攝影機與 3D→2D 投影（set/lookAt/fov/projectX/projectY/projectVisible）", "camera."),
  makeCompletion("hit", vscode.CompletionItemKind.Module, "2D + 3D 統一碰撞檢測（rect/circle/pointRect/pointCircle/box/sphere）", "hit."),
  makeCompletion("key", vscode.CompletionItemKind.Module, "鍵盤狀態（key.down(\"W\")）", "key.down(\"${1|W,A,S,D,Up,Down,Left,Right,Space,Q,E|}\")"),
  makeCompletion("mouse", vscode.CompletionItemKind.Module, "滑鼠狀態（mouse.x / mouse.y / mouse.down）", "mouse."),
  makeCompletion("component", vscode.CompletionItemKind.Keyword, "宣告可重用網頁元件（支援 props 與 slot）", "component ${1:Card}(${2:title:text}):\n\tdiv.card:\n\t\th2 \"{${2:title}}\"\n\t\tslot"),
  makeCompletion("computed", vscode.CompletionItemKind.Keyword, "宣告計算屬性（重繪時自動重算）", "computed ${1:avg} = ${2:stat.mean(scores)}"),
  makeCompletion("watch", vscode.CompletionItemKind.Keyword, "監聽狀態變更並執行回呼", "watch ${1:count} -> {\n\t$0\n}"),
  makeCompletion("router", vscode.CompletionItemKind.Keyword, "宣告 Hash SPA 前端路由區塊", "router:\n\troute \"/\":\n\t\t$0\n\troute \"*\":\n\t\tp \"找不到頁面\""),
  makeCompletion("chart", vscode.CompletionItemKind.Function, "原生響應式 SVG 圖表（line/bar/area/pie）", "chart(type = \"${1|line,bar,area,pie|}\", data = ${2:scores}, labels = ${3:labels}, height = 240, title = \"${4:統計圖}\")"),
  makeCompletion("fetch", vscode.CompletionItemKind.Module, "非同步 HTTP 請求（fetch.get/post/put/delete -> (data, err)）", "fetch.get(\"${1:https://...}\") -> (data, err) {\n\t$0\n}"),
  makeCompletion("ws", vscode.CompletionItemKind.Keyword, "宣告即時 WebSocket 連線", "ws ${1:chat} \"${2:wss://echo.websocket.events}\":\n\ton message(data):\n\t\t$0"),
  makeCompletion("storage", vscode.CompletionItemKind.Module, "安全 JSON localStorage 包裝（get/set/remove/clear）", "storage."),
  makeCompletion("theme", vscode.CompletionItemKind.Module, "深淺主題切換（theme.mode / set / toggle）", "theme.toggle()"),
  makeCompletion("link", vscode.CompletionItemKind.Field, "SPA 導覽連結（自動轉 <a href=\"#/...\">）", "link(to = \"${1:/}\") \"${2:首頁}\""),
  makeCompletion("req", vscode.CompletionItemKind.Module, "script 請求物件（param/query/queryOr/json/jsonOr/body/header/cookie/method/path）", "req."),
  makeCompletion("res", vscode.CompletionItemKind.Module, "script 回應物件（ok/html/json/file/redirect/error/status/header/cookie）", "res."),
  makeCompletion("store", vscode.CompletionItemKind.Module, "script 內建免 SQL 持久化資料倉（set/get/inc/dec/push/allJson/removeAt/save/load）", "store."),
  makeCompletion("before", vscode.CompletionItemKind.Keyword, "script 中介層 hook（每個請求前執行）", "before:\n\t$0"),
  makeCompletion("static", vscode.CompletionItemKind.Keyword, "script 靜態檔案掛載", "static \"${1:/web}\" -> \"${2:./dist}\""),
  makeCompletion("cors", vscode.CompletionItemKind.Property, "一鍵啟用 script CORS", "cors = true"),
  makeCompletion("port", vscode.CompletionItemKind.Property, "設定 script 監聽埠號", "port = ${1:3000}"),
  makeCompletion("put", vscode.CompletionItemKind.Keyword, "宣告 script PUT 路由", "put \"${1:/api/item/:id}\":\n\t$0"),
  makeCompletion("delete", vscode.CompletionItemKind.Keyword, "宣告 script DELETE 路由", "delete \"${1:/api/item/:id}\":\n\t$0"),
  makeCompletion("try", vscode.CompletionItemKind.Keyword, "錯誤處理區塊（try / catch / finally）", "try {\n\t$0\n} catch err {\n\t\n}"),
  makeCompletion("throw", vscode.CompletionItemKind.Keyword, "拋出錯誤訊息至 catch", "throw \"${1:發生錯誤}\""),
  makeCompletion("regex", vscode.CompletionItemKind.Module, "正規表達式模組（test/find/replace/count）", "regex."),
  makeCompletion("crypto", vscode.CompletionItemKind.Module, "加密與隨機雜湊（uuid/sha256/hmac/token/base64Encode/base64Decode）", "crypto."),
  makeCompletion("auth", vscode.CompletionItemKind.Module, "HS256 JWT 與加鹽密碼雜湊（sign/verify/hashPassword/verifyPassword）", "auth."),
  makeCompletion("http", vscode.CompletionItemKind.Module, "後端 HTTP 用戶端（get/post/put/delete）", "http."),
  makeCompletion("json", vscode.CompletionItemKind.Module, "JSON 工具（get/has/pretty/valid）", "json."),
  makeCompletion("url", vscode.CompletionItemKind.Module, "URL 編解碼（encode/decode）", "url."),
  makeCompletion("path", vscode.CompletionItemKind.Module, "路徑工具（join/ext/name/dir）", "path."),
  makeCompletion("log", vscode.CompletionItemKind.Module, "帶時間戳記的結構化紀錄（info/warn/error）", "log."),
  makeCompletion("typeof", vscode.CompletionItemKind.Function, "回傳值的型別名稱", "typeof(${1:x})"),
  makeCompletion("use", vscode.CompletionItemKind.Keyword, "跨檔案匯入模組（相對目前檔案路徑）", "use \"${1:modules/geo.bag}\""),
  makeCompletion("extend", vscode.CompletionItemKind.Keyword, "為自訂 struct/type 擴充方法（內含 this）", "extend ${1:Vec2}:\n\tfunc ${2:len}():${3:num} {\n\t\treturn $0\n\t}"),
  makeCompletion("vec", vscode.CompletionItemKind.Module, "2D/3D 向量模組（len2/len3/dot2/dot3/dist2/dist3/angle2）", "vec."),
  makeCompletion("light", vscode.CompletionItemKind.Module, "3D 動態平行光源（light.set(dx, dy, dz, ambient)）", "light.set(${1:0.5}, ${2:0.85}, ${3:-0.45}, ${4:0.25})"),
  makeCompletion("hit3d", vscode.CompletionItemKind.Module, "3D 碰撞檢測（hit3d.box / hit3d.sphere）", "hit3d."),
  makeCompletion("badge", vscode.CompletionItemKind.Function, "視窗徽章元件（ext window）", "badge \"${1:狀態}\""),
  makeCompletion("code", vscode.CompletionItemKind.Function, "視窗等寬程式碼區塊（ext window）", "code \"${1:STATUS}\""),
  makeCompletion("spacer", vscode.CompletionItemKind.Function, "視窗間距元件（ext window）", "spacer(${1:8})"),
  makeCompletion("textarea", vscode.CompletionItemKind.Function, "視窗多行文字框（ext window）", "textarea(placeholder = \"${1:備註}\", bind = ${2:note})"),
  makeCompletion("select", vscode.CompletionItemKind.Function, "視窗下拉選單（ext window）", "select \"${1:模式}\" (options = [\"${2:A}\", \"${3:B}\"], bind = ${4:mode})"),
  makeCompletion("radio", vscode.CompletionItemKind.Function, "視窗單選按鈕（ext window）", "radio \"${1:深色}\" (value = \"${2:dark}\", bind = ${3:themeMode})"),
  makeCompletion("col", vscode.CompletionItemKind.Keyword, "視窗垂直排列容器（ext window）", "col:\n\t$0"),
  makeCompletion("card", vscode.CompletionItemKind.Keyword, "視窗卡片容器（ext window）", "card \"${1:標題}\":\n\t$0"),
  makeCompletion("scroll", vscode.CompletionItemKind.Keyword, "視窗捲動容器（ext window）", "scroll(height = ${1:200}):\n\t$0"),
  makeCompletion("tabs", vscode.CompletionItemKind.Keyword, "視窗分頁容器（ext window）", "tabs(bind = ${1:tab}):\n\ttab \"${2:分頁一}\":\n\t\t$0"),
  makeCompletion("after", vscode.CompletionItemKind.Keyword, "script 一次性延遲排程（毫秒）", "after ${1:1000}:\n\t$0"),
  makeCompletion("every", vscode.CompletionItemKind.Keyword, "script 定期背景排程（毫秒）", "every ${1:60000}:\n\t$0"),
  makeCompletion("pub", vscode.CompletionItemKind.Keyword, "公開模組宣告（供其他檔案 use 匯入）", "pub "),
  makeCompletion("as", vscode.CompletionItemKind.Keyword, "模組命名空間別名（use \"mod.bag\" as m）", "as "),
  makeCompletion("weak", vscode.CompletionItemKind.Keyword, "建立弱參考（weak(obj) / weak T）", "weak(${1:obj})"),
  makeCompletion("async", vscode.CompletionItemKind.Keyword, "宣告非同步函式（回傳 Task<R>）", "async func ${1:name}(${2:n}: num): ${3:num} {\n\treturn $0\n}"),
  makeCompletion("await", vscode.CompletionItemKind.Keyword, "等待 Task 完成並取得結果", "await ${1:task}"),
  makeCompletion("spawn", vscode.CompletionItemKind.Keyword, "在背景執行緒啟動任務", "spawn {\n\treturn $0\n}"),
  makeCompletion("channel", vscode.CompletionItemKind.Function, "建立執行緒安全通道 Channel<T>", "channel<${1:num}>()"),
  makeCompletion("mutex", vscode.CompletionItemKind.Function, "建立執行緒安全互斥鎖 Mutex<T>", "mutex<${1:num}>(${2:0})"),
  makeCompletion("arc", vscode.CompletionItemKind.Module, "ARC 參考計數控制（retain/release/strongCount/weakCount/liveCount）", "arc."),
  makeCompletion("db", vscode.CompletionItemKind.Module, "內建 SQLite 資料庫（open/exec/execParams/query/queryParams/queryScalar/queryNum/begin/commit/rollback/close）", "db."),
  makeCompletion("bytes", vscode.CompletionItemKind.Module, "二進位緩衝區（new/fromText/toText/toHex/fromHex/readFile/writeFile/len/get/set/push/concat/slice）", "bytes."),
  makeCompletion("csv", vscode.CompletionItemKind.Module, "CSV 解析模組（parse/rowCount/readFile）", "csv."),
  makeCompletion("toml", vscode.CompletionItemKind.Module, "TOML 解析模組（get/toJson）", "toml."),
  makeCompletion("zip", vscode.CompletionItemKind.Module, "ZIP 壓縮檔模組（create/addText/readText/list）", "zip."),
  makeCompletion("process", vscode.CompletionItemKind.Module, "子行程控制（run/pid/exit）", "process."),
  makeCompletion("assert", vscode.CompletionItemKind.Function, "單元測試斷言（cond 為 false 時失敗）", "assert(${1:cond})"),
  makeCompletion("assertEq", vscode.CompletionItemKind.Function, "單元測試相等斷言", "assertEq(${1:actual}, ${2:expected})"),
  makeCompletion("assertNe", vscode.CompletionItemKind.Function, "單元測試不相等斷言", "assertNe(${1:actual}, ${2:unexpected})"),
  makeCompletion("dialog", vscode.CompletionItemKind.Module, "原生系統對話框（openFile/saveFile/message）", "dialog."),
  makeCompletion("clipboard", vscode.CompletionItemKind.Module, "系統剪貼簿（get/set）", "clipboard."),
  makeCompletion("texture", vscode.CompletionItemKind.Module, "2D/3D 紋理載入與建立（load/createChecker/width/height）", "texture."),
  makeCompletion("model", vscode.CompletionItemKind.Module, "3D OBJ / glTF / GLB 模型載入（load/vertexCount/triangleCount）", "model."),
  makeCompletion("audio", vscode.CompletionItemKind.Module, "遊戲音效與 BGM（play/playBgm/stop/tone）", "audio."),
  makeCompletion("menubar", vscode.CompletionItemKind.Keyword, "視窗頂部選單列（ext window M6）", "menubar:\n\tmenu \"${1:檔案}\":\n\t\titem \"${2:開啟...}\" -> { $0 }"),
  makeCompletion("contextmenu", vscode.CompletionItemKind.Keyword, "視窗右鍵彈出選單（ext window M6）", "contextmenu \"${1:右鍵選單}\":\n\titem \"${2:動作}\" -> { $0 }"),
  makeCompletion("table", vscode.CompletionItemKind.Function, "萬列虛擬捲動表格（ext window M6）", "table(headers = [\"${1:列}\", \"${2:名稱}\"], rows = ${3:rows}, height = 240)"),
  makeCompletion("canvas", vscode.CompletionItemKind.Function, "自訂 Painter 繪圖畫布（ext window M6）", "canvas(width = 360, height = 160, cmds = ${1:canvasCmds})"),
  makeCompletion("shortcut", vscode.CompletionItemKind.Keyword, "視窗全域快捷鍵（ext window M6）", "shortcut \"${1:Ctrl+S}\" -> {\n\t$0\n}"),
];

const HOVER_DOCS = {
  var: "**var** — 宣告可變變數；未標註 `:型別` 時預設為 `any`。",
  const: "**const** — 宣告不可重新賦值的常數。",
  list: "**list** — 宣告動態列表（支援字面量 `[1, 2, 3]`、索引、`for-in`、`.add()`、`.pop()`、`.contains()`、`.clear()`、`.length()`）。",
  map: "**map** — 宣告字典（`map ages:num = { \"小明\": 18 }`），支援 `m[k]`、`.has()`、`.remove()`、`.length()`。",
  type: "**type（雙重用法）**\n\n1. **結構體宣告**：`type Point { x: num, y: num }`（支援泛型 `type Box<T>` 與嵌套欄位）。\n2. **命名參數／屬性鍵**：`input(type: num, bind: x)`、`chart(type = \"line\")`（`=` 與 `:` 皆支援）。",
  enum: "**enum** — 宣告代數列舉（`enum Result<T, E> { Ok(val: T), Err(msg: E) }`），搭配窮舉式 `match` 解構。",
  match: "**match** — 模式匹配（支援數字與文字、`{}` 與 `:` 縮排、`else` / `_` 預設分支）。",
  NaN: "**NaN** — 非數字檢測屬性（例如 `if temp.NaN { ... }`）；對 `num` 變數接收 `input` 後必須檢查。",
  input: "**input(...)** — 讀取使用者輸入並綁定至變數，同時支援 `=` 與 `:` 寫法（例如 `input(type: num, bind: x)` 或 `input(placeholder = \"...\", bind = var)`）。",
  random: "**random(min, max)** — 產生 `[min, max]` 範圍內的隨機數。",
  print: "**print(\"...\")** — 輸出文字，支援 `{expr}` 內嵌插值（如 `print(\"答案={rnum}\")`）。",
  func: "**func name(a:num, b:num):num** — 宣告函式，支援 `{}` 與 `:` 縮排兩種區塊寫法。",
  for: "**for x in 起點, 終點, 間隔** — 範圍迴圈（間隔不可為 `0`）。",
  loop: "**loop:** — 無限迴圈，搭配 `break` 與 `continue` 控制流程。",
  onclick: "**onclick** — 網頁點擊事件：`onclick = { count += 1 }` 或 `onclick(href = \"...\")`。",
  include: "**include \"partial.bag\"** — PHP 風格引入局部 `.bag` 元件（相對目前檔案路徑）。",
  raw: "**raw \"...\"** — 在 `<!DOCTYPE web>` 中直接輸出未跳脫的原始 HTML。",
  style: "**style{ ... }** — 在 `<!DOCTYPE web>` 中直接內嵌 `<style>` CSS 樣式。",
  get: "**get \"/path\" (req)** — 在 `<!DOCTYPE script>` 中宣告 HTTP GET 路由。",
  post: "**post \"/path\" (req)** — 在 `<!DOCTYPE script>` 中宣告 HTTP POST 路由。",
  ext: "**ext <module>** — 引入官方擴充（`ext math`、`ext window`、`ext game`）。",
  window: "**window \"Title\" (W x H):** — 宣告桌面 GUI 視窗（需先 `ext window`）。",
  stage: "**stage \"Title\" (W x H):** — 宣告 2D+3D 融合遊戲舞台（需先 `ext game`）。",
  heading: "**heading \"...\"** — 在 `window` 區塊顯示大標題。",
  label: "**label \"...\"** — 在 `window` 區塊顯示文字標籤（支援 `{expr}` 插值）。",
  checkbox: "**checkbox \"...\" (bind = flag)** — 在 `window` 區塊顯示布林核取方塊。",
  slider: "**slider \"...\" (min = 0, max = 100, bind = val)** — 在 `window` 區塊顯示滑桿。",
  progress: "**progress val** — 在 `window` 區塊顯示進度條（0..100）。",
  separator: "**separator** — 在 `window` 區塊繪製水平分隔線。",
  row: "**row:** — 在 `window` 區塊內將子元件水平排列。",
  stat: "**stat.*** — 統計模組：`sum`, `mean`, `median`, `mode`, `variance`, `stdev`, `rms`, `min`, `max`, `range`, `percentile`, `cov`, `corr`, `linregSlope`, `linregIntercept`, `zscore`。",
  calc: "**calc.*** — 數值微積分模組：`diff`, `diff2`, `integrate`, `simpson`, `root`, `bisect`, `limit`。",
  vec: "**vec.*** — 2D/3D 向量模組：`len2`, `len3`, `dot2`, `dot3`, `dist2`, `dist3`, `angle2`。",
  sys: "**sys.*** — 系統模組：`sleep`, `env`, `os`, `cwd`, `exec`。",
  use: "**use \"path.bag\"** — 跨檔案匯入模組（自動遞迴去重）。",
  extend: "**extend Type:** — 為自訂 `type` 擴充方法（支援 `this.field` 與 `v.method()`）。",
  draw: "**draw.*** — 2D+3D 統一繪圖介面（`ext game`）：`clear`, `rect`, `roundRect`, `circle`, `circleOutline`, `ellipse`, `pixel`, `line`, `line3d`, `triangle`, `text`, `grid`, `plane`, `box`, `cube`, `pyramid`, `cylinder`, `cone`, `sphere`, `billboard`, `label3d`。",
  draw3d: "**draw3d.*** — `draw.*` 的 3D 相容別名（建議直接用統一的 `draw.*`）。",
  camera: "**camera.*** — 3D 攝影機與投影：`set`, `lookAt`, `fov`, `projectX`, `projectY`, `projectVisible`。",
  light: "**light.set(dx, dy, dz, ambient)** — 設定 3D 動態平行光源方向與環境光。",
  hit: "**hit.*** — 2D+3D 統一碰撞檢測：`rect`, `circle`, `pointRect`, `pointCircle`, `box`, `sphere`。",
  hit3d: "**hit3d.*** — `hit.*` 的 3D 相容別名。",
  key: "**key.*** — 鍵盤狀態：`down`, `pressed`, `released`。",
  mouse: "**mouse.*** — 滑鼠狀態：`x`, `y`, `down`, `clicked`, `rightDown`。",
  weak: "**weak** — 弱參考型別或建構式（`weak T` / `weak(obj)` / `w.upgrade()`），用來打破循環參考防止記憶體洩漏。",
  arc: "**arc.*** — ARC 原子參考計數工具：`retain`, `release`, `strongCount`, `weakCount`, `liveCount`。",
  pub: "**pub** — 標記模組內公開的函式、型別、列舉或常數，供其他 `.bag` 檔透過 `use \"...\" as alias` 存取。",
  async: "**async func f(...): R** — 宣告非同步函式，自動回傳 `Task<R>` 並在背景執行緒執行。",
  await: "**await task** — 等待 `Task<R>` 完成並取得回傳值。",
  spawn: "**spawn { ... }** — 啟動背景任務並回傳 `Task<R>`。",
  channel: "**channel<T>()** — 建立執行緒安全通道 `Channel<T>`（支援 `.send`, `.recv`, `.tryRecv`, `.close`）。",
  mutex: "**mutex<T>(init)** — 建立執行緒安全互斥鎖 `Mutex<T>`（支援 `.get`, `.set`, `.update(x => ...)`）。",
  db: "**db.*** — 內建真實 SQLite 引擎：`open`, `exec`, `execParams`, `query`, `queryParams`, `queryScalar`, `queryNum`, `begin`, `commit`, `rollback`, `close`。",
  bytes: "**bytes.*** — 二進位緩衝區：`new`, `fromText`, `toText`, `toHex`, `fromHex`, `readFile`, `writeFile`, `len`, `get`, `set`, `push`, `concat`, `slice`。",
  csv: "**csv.*** — CSV 解析：`parse`, `rowCount`, `readFile`。",
  toml: "**toml.*** — TOML 解析：`get`, `toJson`。",
  zip: "**zip.*** — ZIP 壓縮檔：`create`, `addText`, `readText`, `list`。",
  process: "**process.*** — 子行程：`run`, `pid`, `exit`。",
  assert: "**assert(cond)** — 單元測試斷言（搭配 `braiter test` 使用）。",
  assertEq: "**assertEq(actual, expected)** — 單元測試相等斷言。",
  assertNe: "**assertNe(actual, unexpected)** — 單元測試不相等斷言。",
  dialog: "**dialog.*** — 原生系統對話框（`ext window`）：`openFile`, `saveFile`, `message`。",
  clipboard: "**clipboard.*** — 系統剪貼簿（`ext window`）：`get`, `set`。",
  texture: "**texture.*** — 2D/3D 紋理（`ext game`）：`load`（PNG/JPG）, `createChecker`, `width`, `height`。",
  model: "**model.*** — 3D 模型載入（`ext game`）：`load`（.obj/.gltf/.glb）, `vertexCount`, `triangleCount`。",
  audio: "**audio.*** — 音訊播放（`ext game`）：`play`, `playBgm`, `stop`, `tone`。",
};

function activate(context) {
  const diagnostics = vscode.languages.createDiagnosticCollection("braiter");
  context.subscriptions.push(diagnostics);

  const lsp = new BraiterLspClient(diagnostics);
  lsp.start();
  context.subscriptions.push({ dispose: () => lsp.stop() });

  const defProvider = vscode.languages.registerDefinitionProvider("braiter", {
    async provideDefinition(doc, pos) {
      if (!lsp.ready) return null;
      const res = await lsp.request("textDocument/definition", {
        textDocument: { uri: doc.uri.toString() },
        position: { line: pos.line, character: pos.character },
      });
      if (!res || !res.uri) return null;
      return new vscode.Location(vscode.Uri.parse(res.uri), new vscode.Range(res.range.start.line, res.range.start.character, res.range.end.line, res.range.end.character));
    },
  });

  const refProvider = vscode.languages.registerReferenceProvider("braiter", {
    async provideReferences(doc, pos) {
      if (!lsp.ready) return [];
      const res = await lsp.request("textDocument/references", {
        textDocument: { uri: doc.uri.toString() },
        position: { line: pos.line, character: pos.character },
      });
      return (res || []).map((r) => new vscode.Location(vscode.Uri.parse(r.uri), new vscode.Range(r.range.start.line, r.range.start.character, r.range.end.line, r.range.end.character)));
    },
  });

  const renameProvider = vscode.languages.registerRenameProvider("braiter", {
    async provideRenameEdits(doc, pos, newName) {
      if (!lsp.ready) return null;
      const res = await lsp.request("textDocument/rename", {
        textDocument: { uri: doc.uri.toString() },
        position: { line: pos.line, character: pos.character },
        newName,
      });
      if (!res || !res.changes) return null;
      const edit = new vscode.WorkspaceEdit();
      for (const [uriStr, edits] of Object.entries(res.changes)) {
        const uri = vscode.Uri.parse(uriStr);
        for (const e of edits) {
          edit.replace(uri, new vscode.Range(e.range.start.line, e.range.start.character, e.range.end.line, e.range.end.character), e.newText);
        }
      }
      return edit;
    },
  });

  const inlayProvider = vscode.languages.registerInlayHintsProvider("braiter", {
    async provideInlayHints(doc) {
      if (!lsp.ready) return [];
      const res = await lsp.request("textDocument/inlayHint", {
        textDocument: { uri: doc.uri.toString() },
      });
      return (res || []).map((h) => new vscode.InlayHint(new vscode.Position(h.position.line, h.position.character), h.label, vscode.InlayHintKind.Type));
    },
  });

  const dapFactory = vscode.debug.registerDebugAdapterDescriptorFactory("braiter", {
    createDebugAdapterDescriptor() {
      return new vscode.DebugAdapterExecutable("braiter", ["dap"]);
    },
  });

  const INPUT_ARG_COMPLETIONS = [
    makeCompletion("type", vscode.CompletionItemKind.Property, "輸入型別（例如 type: num 或 type = \"number\"）", "type: ${1|num,text|}"),
    makeCompletion("placeholder", vscode.CompletionItemKind.Property, "輸入提示文字", "placeholder: \"${1:請輸入：}\""),
    makeCompletion("bind", vscode.CompletionItemKind.Property, "綁定變數（數值須搭配 .NaN 檢查）", "bind: ${1:temp}"),
  ];

  const mergeCompletions = (primary, fallback) => {
    const seen = new Set();
    const out = [];
    for (const item of [...primary, ...fallback]) {
      const key = typeof item.label === "string" ? item.label : item.label.label;
      if (!seen.has(key)) {
        seen.add(key);
        out.push(item);
      }
    }
    return out;
  };

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    "braiter",
    {
      async provideCompletionItems(document, position) {
        const prefix = document
          .lineAt(position)
          .text.slice(0, position.character);
        const trimmedPrefix = prefix.trimEnd();
        let lspItems = [];
        if (lsp.ready) {
          const res = await lsp.request("textDocument/completion", {
            textDocument: { uri: document.uri.toString() },
            position: { line: position.line, character: position.character },
          });
          if (Array.isArray(res) && res.length > 0) {
            lspItems = res.map((it) => {
              const ci = new vscode.CompletionItem(it.label, it.kind || vscode.CompletionItemKind.Text);
              if (it.detail) ci.detail = it.detail;
              if (it.documentation) ci.documentation = new vscode.MarkdownString(it.documentation);
              return ci;
            });
          }
        }
        if (trimmedPrefix.endsWith("<")) {
          return mergeCompletions(lspItems, DOCTYPE_COMPLETIONS);
        }
        if (trimmedPrefix.endsWith(":")) {
          return mergeCompletions(lspItems, TYPE_COMPLETIONS);
        }
        if (prefix.endsWith(".")) {
          return lspItems.length > 0 ? lspItems : MEMBER_COMPLETIONS;
        }
        const inputIdx = prefix.lastIndexOf("input(");
        if (inputIdx !== -1 && !prefix.slice(inputIdx + 6).includes(")")) {
          return mergeCompletions(INPUT_ARG_COMPLETIONS, lspItems);
        }
        return mergeCompletions(lspItems, GENERAL_COMPLETIONS);
      },
    },
    ".",
    ":",
    "<",
    "("
  );

  const hoverProvider = vscode.languages.registerHoverProvider("braiter", {
    async provideHover(document, position) {
      if (lsp.ready) {
        const res = await lsp.request("textDocument/hover", {
          textDocument: { uri: document.uri.toString() },
          position: { line: position.line, character: position.character },
        });
        if (res && res.contents && res.contents.value) {
          return new vscode.Hover(new vscode.MarkdownString(res.contents.value));
        }
      }
      const range = document.getWordRangeAtPosition(position);
      if (!range) {
        return null;
      }
      const word = document.getText(range);
      if (word === "type") {
        const after = document.lineAt(position).text.slice(range.end.character).trimStart();
        if (after.startsWith(":") || after.startsWith("=")) {
          return new vscode.Hover(
            new vscode.MarkdownString("**type（命名參數／屬性鍵）** — 用於 `input(type: num, bind: x)`、`input(type = \"text\", bind = x)`、`chart(type = \"line\")` 等；在結構宣告 `type Point { ... }` 中則作為關鍵字。"),
            range
          );
        }
      }
      const doc = HOVER_DOCS[word];
      if (!doc) {
        return null;
      }
      return new vscode.Hover(new vscode.MarkdownString(doc), range);
    },
  });

  context.subscriptions.push(
    defProvider,
    refProvider,
    renameProvider,
    inlayProvider,
    dapFactory,
    completionProvider,
    hoverProvider,
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId === "braiter" && lsp.ready) {
        lsp.notify("textDocument/didOpen", { textDocument: { uri: doc.uri.toString(), languageId: "braiter", version: doc.version, text: doc.getText() } });
      } else {
        runCheck(doc, diagnostics);
      }
    }),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId === "braiter" && lsp.ready) {
        lsp.notify("textDocument/didChange", { textDocument: { uri: e.document.uri.toString(), version: e.document.version }, contentChanges: [{ text: e.document.getText() }] });
      }
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (doc.languageId === "braiter" && lsp.ready) {
        lsp.notify("textDocument/didSave", { textDocument: { uri: doc.uri.toString() }, text: doc.getText() });
      } else {
        runCheck(doc, diagnostics);
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId === "braiter" && lsp.ready) {
        lsp.notify("textDocument/didClose", { textDocument: { uri: doc.uri.toString() } });
      }
      diagnostics.delete(doc.uri);
    }),
    vscode.commands.registerCommand("braiter.runFile", () => saveAndSend("run")),
    vscode.commands.registerCommand("braiter.buildFile", () => saveAndSend("build")),
    vscode.commands.registerCommand("braiter.checkFile", () => {
      const editor = vscode.window.activeTextEditor;
      if (editor && editor.document.languageId === "braiter") {
        runCheck(editor.document, diagnostics);
      }
    }),
    vscode.commands.registerCommand("braiter.debugFile", () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "braiter") {
        vscode.window.showWarningMessage("請先開啟一個 .bag 檔案。");
        return;
      }
      vscode.debug.startDebugging(undefined, {
        type: "braiter",
        request: "launch",
        name: "Debug Braiter File",
        program: editor.document.fileName,
        stopOnEntry: false,
      });
    }),
    vscode.commands.registerCommand("braiter.restartLsp", () => {
      lsp.stop();
      lsp.start();
      vscode.window.showInformationMessage("Braiter Language Server restarted.");
    }),
    vscode.window.onDidCloseTerminal((term) => {
      if (term === sharedTerminal) {
        sharedTerminal = null;
      }
    })
  );

  for (const doc of vscode.workspace.textDocuments) {
    runCheck(doc, diagnostics);
  }
}

function deactivate() {}

module.exports = {
  activate,
  deactivate,
};
