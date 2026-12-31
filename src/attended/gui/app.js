"use strict";
const $ = id => document.getElementById(id);
const token = location.hash.slice(1);
history.replaceState(null, "", "/");
const headers = {Authorization: "Bearer " + token};
let session = 0, busy = false, previousTasks, ticket, ended = false;

function render(data) {
  const {state, interfaces, admin} = data;
  const {phase, peer, status} = state;
  if (!$("ip").length) {
    for (const [ip, name] of interfaces) $("ip").add(new Option(ip + "（" + name + "）", ip));
  }
  if (session !== data.session) {
    previousTasks = ticket = undefined;
    $("phrase").value = "";
    session = data.session;
  }
  $("priv").textContent = admin ? "注意，当前程序具有管理员权限。" : "";
  $("badge").textContent = {idle:"未连接", waiting:"等待中", connecting:"连接中", pairing:"待核对", active:status?.paused ? "已暂停" : "已配对"}[phase];
  for (const name of ["idle", "waiting", "pairing", "active"]) $(name).hidden = phase !== name;
  $("history").hidden = phase !== "active";
  $("stop").hidden = phase === "idle";
  $("stop").textContent = phase === "pairing" ? "拒绝连接" : phase === "active" ? "结束协助" : "取消等待";
  const title = $("title"), tip = $("tip");
  if (phase === "idle") {
    title.textContent = session ? "协助已结束" : "开启现场协助";
    tip.textContent = session ? "若连接失败，请核对网络后重新配对。" : "选择与维修端相同的网络，开始后将生成临时连接地址。";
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
    $("logRequest").hidden = !grant;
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
        const label = {logs:"日志索引", log_messages:"日志正文", command:"命令", diagnose:"诊断", system:"系统版本", hardware:"硬件", drivers:"驱动与设备", disk:"磁盘", battery:"电池", performance:"性能", crash:"崩溃记录", network:"网卡统计"}[t.kind];
        row.textContent = "#" + t.id + " " + label + "　" +
          ({running:"进行中",completed:"已完成",failed:"失败",cancelled:"已取消",cancelling:"取消中"})[t.state];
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
    if (!data.ok) $("error").textContent = "操作未生效，请检查网络、会话状态或确认词。";
    render(data);
  } catch {
    ended = true;
    document.querySelector("main").hidden = true;
    $("badge").textContent = "页面已失效";
    $("footer").textContent = "无法连接本机程序。请关闭此页并重新启动 MendLAN。";
  } finally { busy = false; }
}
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
