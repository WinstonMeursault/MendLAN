"use strict";
const $ = id => document.getElementById(id);
const token = location.hash.slice(1);
history.replaceState(null, "", "/");
const headers = {Authorization: "Bearer " + token};
let session = 0, busy = false, previousTasks, ticket, ended = false;

const labels = {logs:"日志索引", log_messages:"日志正文", command:"命令", diagnose:"诊断", system:"系统版本", hardware:"硬件", drivers:"驱动与设备", disk:"磁盘", battery:"电池", performance:"性能", crash:"崩溃记录", network:"网卡统计"};
const recent = [];
function record(action) {
  recent.unshift([new Date().toLocaleTimeString([], {hour12:false}), action]);
  recent.length = Math.min(5, recent.length);
}

const endings = {
  ready: ["开启现场协助", "选择与维修端相同的网络，开始后将生成临时连接地址。"],
  cancelled: ["已取消等待", "本机已停止监听。需要协助时可重新开始。"],
  declined: ["已拒绝连接", "对方未获得诊断权限。请先确认维修人员身份。"],
  pair_timeout: ["配对已超时", "重新开始连接，并在 60 秒内核对全部五组字符。"],
  unconfirmed: ["双方未完成确认", "对方未确认或连接中断。请核实设备，再重新配对。"],
  listen_failed: ["无法开始监听", "请检查所选网络是否仍已连接，切换网卡后重试。"],
  permission_denied: ["本机权限受限", "请检查系统是否允许此程序使用本地网络。"],
  connection_failed: ["未能建立连接", "检查双方的网络和软件版本，再重新配对。"],
  disconnected: ["协助连接中断", "请核对网络和已完成的操作，再重新配对。"],
  expired: ["协助时间已到", "需要继续时请重新配对。"],
  owner_closed: ["你已结束协助", "已发出的数据和已完成的修改无法撤回。"],
  peer_closed: ["维修端已结束协助", "需要继续时请重新配对。"]
};

function render(data, action) {
  const {state, interfaces, admin, machine} = data;
  const os = {macos:"macOS", windows:"Windows", linux:"Linux"}[machine.platform] || machine.platform;
  $("machine").textContent = os + " / " + machine.arch + (machine.threads ? " / " + machine.threads + " 个可用线程" : "") + "\nMendLAN " + machine.version;
  const {phase, peer, status} = state;
  if (!$("ip").length) {
    for (const [ip, name, rank] of interfaces) {
      const note = ["", "链路本地", "可能是虚拟网卡", "未连接", "仅本机测试"][rank];
      $("ip").add(new Option([ip, name, note].filter(Boolean).join(" / "), ip));
    }
  }
  if (session !== data.session) {
    previousTasks = ticket = undefined;
    $("phrase").value = "";
    session = data.session;
  }
  $("priv").textContent = admin ? "注意，当前程序具有管理员权限。" : "";
  $("badge").textContent = {offline:"本机体检",idle:"未连接", waiting:"等待中", connecting:"连接中", pairing:"待核对", active:status?.paused ? "已暂停" : "已配对"}[phase];
  for (const name of ["idle", "offline", "waiting", "pairing", "active"]) $(name).hidden = phase !== name;
  $("permissions").hidden = $("history").hidden = phase !== "active";
  if (phase !== "active") {
    recent.length = 0;
    previousTasks = ticket = undefined;
    for (const id of ["activity","tasks","access","live","line","logScope","shell","warning"]) $(id).textContent = "";
    $("phrase").value = "";
    $("logReject").onclick = $("logShare").onclick = null;
  }
  if (phase !== "waiting") $("address").textContent = "";
  if (phase !== "pairing") $("code").textContent = "";
  $("stop").hidden = phase === "idle";
  $("stop").textContent = phase === "pairing" ? "拒绝连接" : phase === "active" ? "结束协助" : "取消等待";
  const title = $("title"), tip = $("tip");
  if (phase !== "offline") {
    $("preview").textContent = $("checks").textContent = "";
    $("results").hidden = true;
  }
  if (phase === "offline") {
    const {preview, failure, index, total, kind} = state;
    $("meter").hidden = !!(failure || preview);
    $("results").hidden = !preview;
    $("stop").textContent = preview || failure ? "清除并返回" : "取消体检";
    title.textContent = failure ? "体检未完成" : preview ? "核对体检结果" : "正在检查本机";
    tip.textContent = failure ? "采集失败，请检查权限后重试。" : preview ?
      "仅保存在内存中。包内可能包含硬件型号和时间，请核对后再分享。" :
      (kind ? index + " / " + total + "　" + labels[kind] : "准备中");
    $("meter").max = total || 9;
    $("meter").value = (index || 1) - 1;
    if (preview && $("preview").textContent !== preview) {
      $("preview").textContent = preview;
      $("checks").textContent = "";
      for (const row of preview.trim().split("\n").map(JSON.parse)) {
        const item = document.createElement("div");
        const issues = [row.reason, row.result?.issue, ...(row.result?.issues || [])].filter(Boolean);
        item.textContent = labels[row.kind] + "　" + (issues.length ? issues.join(", ") : "已完成");
        $("checks").append(item);
      }
    }
  } else if (phase === "idle") {
    [title.textContent, tip.textContent] = endings[state.reason] || endings.ready;
    $("line").textContent = $("code").textContent = $("phrase").value = "";
  } else if (phase === "waiting") {
    title.textContent = "等待维修端连接";
    tip.textContent = "请维修人员在主控电脑上运行 mendlan join 加下方地址。";
    $("address").textContent = state.address;
    $("hint").textContent = state.announce ? "已请求公告。维修端可用 mendlan discover --sessions 查找，未发现时请手动连接。" : "未开启局域网公告。请手动连接。";
  } else if (phase === "connecting" || phase === "pairing") {
    title.textContent = phase === "pairing" ? "核对两端配对码" : "等待双方确认";
    tip.textContent = "连接来自 " + peer + "。任何一组不一致，请立即拒绝。";
    $("code").textContent = state.code || "";
  } else {
    const {paused, review, remaining_seconds: seconds, tasks} = status;
    title.textContent = paused ? "已暂停协助" : review.enabled ? "逐条审批中" : "只读诊断中";
    tip.textContent = "已连接 " + peer + "，剩余 " + Math.floor(seconds / 60) + " 分 " + seconds % 60 + " 秒";
    $("pause").textContent = paused ? "恢复只读诊断" : "暂停协助";
    $("pause").onclick = () => act(paused ? "resume" : "pause");
    $("review").hidden = paused;
    $("review").textContent = review.enabled ? "撤销审批并停止命令" : "开启逐条审批";
    $("review").onclick = () => act(review.enabled ? "readonly" : "review");
    const grant = status.log_request;
    const running = tasks.filter(t => t.state === "running" || t.state === "cancelling");
    $("live").textContent = paused ? "已暂停接收任务" : running.length ?
      "当前任务　" + running.map(t => "#" + t.id + " " + labels[t.kind]).join(" / ") : "等待维修端请求";
    $("access").textContent = paused ? "已暂停，命令审批已关闭" :
      (review.enabled ? "诊断可用，命令逐条审批" : "仅允许只读诊断") + "\n" + (grant ? "日志正文等待核对" : "日志正文须逐页授权");
    if (data.ok && ["pause","resume","review","readonly","deny","approve","log_decision","cancel"].includes(action)) record(action);
    if (!recent.length) record("pair");
    $("activity").replaceChildren(...recent.map(([time, action]) => {
      const item = document.createElement("li");
      const name = {pair:"配对成功",pause:"请求暂停",resume:"请求恢复",review:"请求开启审批",readonly:"请求撤权",deny:"拒绝命令",approve:"提交命令确认",log_decision:"提交正文决定",cancel:"请求停止任务"}[action];
      item.textContent = time + "　" + name;
      return item;
    }));
    $("logRequest").hidden = !grant;
    if (!grant) $("logScope").textContent = "";
    if (grant) {
      const {id, scope:q} = grant;
      $("logScope").textContent = [
        "任务 #" + id + "　" + (q.channel === "system" ? "系统" : "应用程序"),
        q.from + " 至 " + q.to,
        "来源 " + (q.source || "全部") + "　级别 " + q.level,
        "事件编号 " + (q.id.join(", ") || "全部"),
        "第 " + q.page + " 页，最多 " + q.limit + " 条"
      ].join("\n");
      $("logReject").onclick = () => act("log_decision", {id, share:false});
      $("logShare").onclick = () => act("log_decision", {id, share:true});
    }
    const p = review.pending;
    $("proposal").hidden = !p;
    if (ticket !== p?.ticket) $("phrase").value = "";
    ticket = p?.ticket;
    if (!p) $("line").textContent = "";
    if (p) {
      $("shell").textContent = review.shell + (admin ? "（管理员权限）" : "（普通权限）");
      $("line").textContent = p.line;
      $("decision").hidden = p.waiting_for !== "owner";
      $("warning").textContent = $("decision").hidden ? "等待维修端确认，仍可拒绝。" :
        "命令可能修改或删除数据，输出将发给维修端。核对后在 60 秒内输入 " + (admin ? "RUN ADMIN " : "RUN ") + ticket;
    }
    const key = JSON.stringify(tasks);
    if (previousTasks !== key) {
      previousTasks = key;
      $("tasks").textContent = tasks.length ? "" : "暂无任务";
      for (const t of tasks) {
        const row = document.createElement("div");
        const label = labels[t.kind];
        const failure = {
          invalid_data:"数据格式异常，请重试",
          worker_failed:"采集进程异常，请重试",
          collection_failed:"采集失败，请检查本机系统服务",
          access_denied:"未获授权，请与机主核对权限",
          timeout:"已超时，请缩小查询范围",
          component_missing:"系统组件不可用",
          unsupported:"当前系统不支持",
          result_too_large:"结果过大，请缩小查询范围"
        }[t.reason] || "失败，请检查采集条件";
        const stateLabel = {running:"进行中", completed:"已完成", failed:failure,
          cancelled:"任务已停止", cancelling:"已请求取消，等待停止"};
        row.textContent = "#" + t.id + " " + label + "　" + stateLabel[t.state];
        if (t.state === "running") {
          const btn = document.createElement("button");
          btn.textContent = "取消";
          btn.onclick = () => act("cancel", {id:t.id});
          row.append(btn);
        }
        $("tasks").prepend(row);
      }
    }
  }
  document.querySelector("main").hidden = false;
}

function post(action, args={}) {
  return fetch("/api", {method:"POST", keepalive:action==="exit", headers:{
    ...headers, "X-Session":String(session), "X-MendLAN":JSON.stringify({action,...args})
  }});
}

async function act(action, args) {
  if (ended || (busy && action === "state")) return;
  if (busy) {
    const current = session;
    return setTimeout(() => { if (session === current) act(action, args); }, 50);
  }
  busy = true;
  if (action !== "state") $("error").textContent = "";
  try {
    const response = await post(action, args);
    const data = await response.json();
    if (!data.ok && data.state.phase !== "idle") $("error").textContent = "操作未生效，请检查网络、会话状态或确认词。";
    render(data, action);
  } catch {
    ended = true;
    document.querySelector("main").hidden = true;
    $("badge").textContent = "页面已失效";
    $("footer").textContent = "无法连接本机程序。请关闭此页并重新启动 MendLAN。";
  } finally { busy = false; }
}
$("checkup").onclick = () => act("checkup");
$("download").onclick = () => {
  const link = document.createElement("a");
  link.download = "MendLAN-checkup.jsonl";
  link.href = URL.createObjectURL(new Blob([$("preview").textContent], {type:"application/x-ndjson"}));
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
};
$("start").onclick = () => act("start", {ip:$("ip").value, minutes:Number($("minutes").value), announce:$("announce").checked});
$("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText("mendlan join " + $("address").textContent);
    $("copy").textContent = "已复制";
    setTimeout(() => $("copy").textContent = "复制连接命令", 1800);
  } catch { $("error").textContent = "请手动复制连接地址。"; }
};
$("stop").onclick = () => act("stop");
$("pair").onclick = () => act("pair", {code:$("code").textContent});
$("deny").onclick = () => act("deny", {ticket});
$("approve").onclick = () => {
  const phrase = $("phrase").value;
  if (/^RUN (ADMIN )?[0-9]+$/.test(phrase)) act("approve", {ticket, phrase});
  else $("error").textContent = "请按提示输入完整确认词。";
};
addEventListener("pagehide", () => { if (token) post("exit"); });
act("state");
setInterval(() => act("state"), 800);
