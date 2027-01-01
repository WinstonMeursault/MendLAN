"use strict";
const $ = id => document.getElementById(id);
const token = location.hash.slice(1);
history.replaceState(null, "", "/");
const headers = {Authorization: "Bearer " + token};
let session = 0, busy = false, previousTasks, ticket, ended = false;

const recent = [];
function record(action) {
  recent.unshift([new Date().toLocaleTimeString([], {hour12:false}), action]);
  recent.length = Math.min(5, recent.length);
}

const t = (zh, en) => document.documentElement.lang === "en" ? en : zh;

function render(data, action) {
  const labels = {monitor:t("持续性能监控","Performance monitor"), logs:t("日志索引", "Log index"), log_messages:t("日志正文", "Log text"), command:t("命令", "Command"), diagnose:t("诊断", "Diagnosis"), system:t("系统版本", "System"), hardware:t("硬件", "Hardware"), drivers:t("驱动与设备", "Drivers and devices"), disk:t("磁盘", "Disk"), battery:t("电池", "Battery"), performance:t("性能", "Performance"), crash:t("崩溃记录", "Crashes"), network:t("网卡统计", "Network")};
  const endings = {
    ready: [t("开启现场协助", "Start a support session"), t("选择与维修端相同的网络，开始后将生成临时连接地址。", "Choose the network shared with the technician. Starting a session creates a temporary address.")],
    cancelled: [t("已取消等待", "Waiting cancelled"), t("本机已停止监听。需要协助时可重新开始。", "This computer has stopped listening. Start again when ready.")],
    declined: [t("已拒绝连接", "Connection declined"), t("对方未获得诊断权限。请先确认维修人员身份。", "The technician has no access. Confirm their identity before you try again.")],
    pair_timeout: [t("配对已超时", "Pairing timed out"), t("重新开始连接，并在 60 秒内核对全部五组字符。", "Start again and check all five groups within 60 seconds.")],
    unconfirmed: [t("双方未完成确认", "Pairing incomplete"), t("对方未确认或连接中断。请核实设备，再重新配对。", "The other side did not confirm or the connection dropped. Check the device and pair again.")],
    listen_failed: [t("无法开始监听", "Unable to start listening"), t("请检查所选网络是否仍已连接，切换网卡后重试。", "Check that the selected network is connected. Choose another interface and try again.")],
    permission_denied: [t("本机权限受限", "Local permission denied"), t("请检查系统是否允许此程序使用本地网络。", "Check whether the system allows this app to use the local network.")],
    connection_failed: [t("未能建立连接", "Connection failed"), t("检查双方的网络和软件版本，再重新配对。", "Check both networks and app versions, then pair again.")],
    disconnected: [t("协助连接中断", "Connection lost"), t("请核对网络和已完成的操作，再重新配对。", "Check the network and any completed actions before pairing again.")],
    expired: [t("协助时间已到", "Session expired"), t("需要继续时请重新配对。", "Pair again to continue.")],
    owner_closed: [t("你已结束协助", "You ended the session"), t("已发出的数据和已完成的修改无法撤回。", "Data already sent and completed changes cannot be recalled.")],
    peer_closed: [t("维修端已结束协助", "The technician ended the session"), t("需要继续时请重新配对。", "Pair again to continue.")]
  };

  const {state, interfaces, admin, machine} = data;
  const os = {macos:"macOS", windows:"Windows", linux:"Linux"}[machine.platform] || machine.platform;
  $("machine").textContent = os + " / " + machine.arch + (machine.threads ? " / " + machine.threads + t(" 个可用线程", " available threads") : "") + "\nMendLAN " + machine.version;
  const {phase, peer, status} = state;
  if (!$("ip").length || $("ip").lang !== document.documentElement.lang) {
    const selected = $("ip").value;
    $("ip").lang = document.documentElement.lang;
    $("ip").replaceChildren();
    for (const [ip, name, rank] of interfaces) {
      const note = ["", t("链路本地", "Link-local"), t("可能是虚拟网卡", "Possibly virtual"), t("未连接", "Disconnected"), t("仅本机测试", "Local test only")][rank];
      $("ip").add(new Option([ip, name, note].filter(Boolean).join(" / "), ip));
    }
    if (selected) $("ip").value = selected;
  }
  if (session !== data.session) {
    previousTasks = ticket = undefined;
    $("phrase").value = "";
    session = data.session;
  }
  $("priv").textContent = admin ? t("注意，当前程序具有管理员权限。", "Warning, this app has administrator privileges.") : "";
  $("badge").textContent = {offline:t("本机体检", "Local checkup"),idle:t("未连接", "Disconnected"), waiting:t("等待中", "Waiting"), connecting:t("连接中", "Connecting"), pairing:t("待核对", "Verify code"), active:status?.paused ? t("已暂停", "Paused") : t("已配对", "Paired")}[phase];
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
  $("stop").textContent = phase === "pairing" ? t("拒绝连接", "Decline connection") : phase === "active" ? t("结束协助", "End session") : t("取消等待", "Stop waiting");
  const title = $("title"), tip = $("tip");
  if (phase !== "offline") {
    $("results").querySelector("details").open = false;
    $("preview").textContent = $("checks").textContent = "";
    $("results").hidden = true;
  }
  if (phase === "offline") {
    const {preview, failure, index, total, kind} = state;
    $("meter").hidden = !!(failure || preview);
    $("results").hidden = !preview;
    $("stop").textContent = preview || failure ? t("清除并返回", "Clear and return") : t("取消体检", "Cancel checkup");
    title.textContent = failure ? t("体检未完成", "Checkup incomplete") : preview ? t("核对体检结果", "Review checkup results") : t("正在检查本机", "Checking this computer");
    tip.textContent = failure ? t("采集失败，请检查权限后重试。", "Collection failed. Check permissions and try again.") : preview ?
      t("仅保存在内存中。包内可能包含硬件型号和时间，请核对后再分享。", "Held in memory until you download. Review the hardware models and timestamps before sharing.") :
      (kind ? index + " / " + total + "　" + labels[kind] : t("准备中", "Preparing"));
    $("meter").max = total || 9;
    $("meter").value = (index || 1) - 1;
    if (preview && ($("preview").textContent !== preview || !$("checks").childElementCount)) {
      $("preview").textContent = preview;
      $("checks").textContent = "";
      for (const row of preview.trim().split("\n").map(JSON.parse)) {
        const item = document.createElement("div");
        const issues = [row.reason, row.result?.issue, ...(row.result?.issues || [])].filter(Boolean);
        const reasons = {
          no_data:t("没有可用数据","No data available"),
          timeout:t("检查超时","Check timed out"),
          access_denied:t("读取权限不足","Access denied"),
          smart_unavailable:t("无法读取 SMART","SMART unavailable"),
          smart_unsupported:t("不支持 SMART","SMART unsupported"),
          unsupported:t("当前平台不支持","Unsupported on this platform"),
          component_missing:t("缺少系统组件","Missing system component"),
          collection_failed:t("采集失败","Collection failed"),
          other_limit:t("部分信息不可用","Some data unavailable"),
          no_visible_kernel_events:t("没有可见的内核事件","No visible kernel events")
        };
        item.textContent = labels[row.kind] + "　" + (issues.length ?
          [...new Set(issues.map(code => reasons[code] || code))].join(", ") : t("已完成", "Completed"));
        $("checks").append(item);
      }
    }
  } else if (phase === "idle") {
    [title.textContent, tip.textContent] = endings[state.reason] || endings.ready;
    $("line").textContent = $("code").textContent = $("phrase").value = "";
  } else if (phase === "waiting") {
    title.textContent = t("等待维修端连接", "Waiting for the technician");
    tip.textContent = t("请维修人员在主控电脑上运行 mendlan join 加下方地址。", "Ask the technician to run mendlan join followed by this address.");
    $("address").textContent = state.address;
    $("hint").textContent = state.announce ? t("已请求公告。维修端可用 mendlan discover --sessions 查找，未发现时请手动连接。", "Discovery requested. The technician can use mendlan discover --sessions or enter the address manually.") : t("未开启局域网公告。请手动连接。", "Discovery is off. Enter the address manually.");
  } else if (phase === "connecting" || phase === "pairing") {
    title.textContent = phase === "pairing" ? t("核对两端配对码", "Compare both codes") : t("等待双方确认", "Waiting for both sides");
    tip.textContent = t("连接来自 ", "Request from ") + peer + t("。任何一组不一致，请立即拒绝。", ". Decline if any group differs.");
    $("code").textContent = state.code || "";
  } else {
    const {paused, review, remaining_seconds: seconds, tasks} = status;
    title.textContent = paused ? t("已暂停协助", "Session paused") : review.enabled ? t("逐条审批中", "Per-command review") : t("只读诊断中", "Read-only diagnosis");
    tip.textContent = t("已连接 ", "Connected to ") + peer + t("，剩余 ", ", time left ") + Math.floor(seconds / 60) + t(" 分 ", " min ") + seconds % 60 + t(" 秒", " sec");
    $("pause").textContent = paused ? t("恢复只读诊断", "Resume read-only diagnosis") : t("暂停协助", "Pause session");
    $("pause").onclick = () => act(paused ? "resume" : "pause");
    $("review").hidden = paused || status.managed;
    $("ai").hidden = !status.managed || paused;
    $("aiInfo").hidden = $("allowAi").hidden = status.ai_allowed;
    $("denyAi").hidden = !status.ai_allowed;
    $("review").textContent = review.enabled ? t("撤销审批并停止命令", "Revoke review and stop commands") : t("开启逐条审批", "Enable per-command review");
    $("review").onclick = () => act(review.enabled ? "readonly" : "review");
    const grant = status.log_request;
    const running = tasks.filter(task => task.state === "running" || task.state === "cancelling");
    $("live").textContent = paused ? t("已暂停接收任务", "New tasks paused") : running.length ?
      t("当前任务　", "Current tasks  ") + running.map(task => "#" + task.id + " " + labels[task.kind]).join(" / ") : t("等待维修端请求", "Waiting for a request");
    $("access").textContent = paused ? t("已暂停，命令审批已关闭", "Paused, command review disabled") :
      (review.enabled ? t("诊断可用，命令逐条审批", "Diagnostics allowed, commands require review") : t("仅允许只读诊断", "Read-only diagnostics")) + "\n" + (grant ? t("日志正文等待核对", "Log text pending review") : t("日志正文须逐页授权", "Each page of log text requires approval"));
    if (status.managed && !paused) $("access").textContent = status.ai_allowed ?
      t("只读诊断，已授权 AI 访问", "Read-only diagnostics, AI access granted") :
      t("只读诊断，未授权 AI 访问", "Read-only diagnostics, AI access off");
    if (data.ok && ["allow_ai","deny_ai","pause","resume","review","readonly","deny","approve","log_decision","cancel"].includes(action)) record(action);
    if (!recent.length) record("pair");
    $("activity").replaceChildren(...recent.map(([time, action]) => {
      const item = document.createElement("li");
      const name = {allow_ai:t("请求允许 AI 访问","AI approval requested"),deny_ai:t("请求撤销 AI 访问","AI revocation requested"),pair:t("配对成功", "Paired"),pause:t("请求暂停", "Pause requested"),resume:t("请求恢复", "Resume requested"),review:t("请求开启审批", "Review requested"),readonly:t("请求撤权", "Revocation requested"),deny:t("拒绝命令", "Command declined"),approve:t("提交命令确认", "Command confirmation sent"),log_decision:t("提交正文决定", "Log decision sent"),cancel:t("请求停止任务", "Task stop requested")}[action];
      item.textContent = time + "　" + name;
      return item;
    }));
    $("logRequest").hidden = !grant;
    if (!grant) $("logScope").textContent = "";
    if (grant) {
      const {id, scope:q} = grant;
      $("logScope").textContent = [
        t("任务 #", "Task #") + id + "　" + (q.channel === "system" ? t("系统", "System") : t("应用程序", "Application")),
        q.from + t(" 至 ", " to ") + q.to,
        t("来源 ", "Source ") + (q.source || t("全部", "All")) + t("　级别 ", "  Level ") + q.level,
        t("事件编号 ", "Event IDs ") + (q.id.join(", ") || t("全部", "All")),
        t("第 ", "Page ") + q.page + t(" 页，最多 ", ", up to ") + q.limit + t(" 条", " events")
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
      $("shell").textContent = review.shell + (admin ? t("（管理员权限）", " (administrator)") : t("（普通权限）", " (standard user)"));
      $("line").textContent = p.line;
      $("decision").hidden = p.waiting_for !== "owner";
      $("warning").textContent = $("decision").hidden ? t("等待维修端确认，仍可拒绝。", "Waiting for the technician to confirm. You can still decline.") :
        t("命令可能修改或删除数据，输出将发给维修端。核对后在 60 秒内输入 ", "This command can change or delete data. Output goes to the technician. Review and type the following within 60 seconds: ") + (admin ? "RUN ADMIN " : "RUN ") + ticket;
    }
    const key = JSON.stringify(tasks);
    if (previousTasks !== key) {
      previousTasks = key;
      $("tasks").textContent = tasks.length ? "" : t("暂无任务", "No tasks yet");
      for (const task of tasks) {
        const row = document.createElement("div");
        const label = labels[task.kind];
        const failure = {
          invalid_data:t("数据格式异常，请重试", "Invalid data. Try again."),
          worker_failed:t("采集进程异常，请重试", "Collector stopped unexpectedly. Try again."),
          collection_failed:t("采集失败，请检查本机系统服务", "Collection failed. Check local system services."),
          access_denied:t("未获授权，请与机主核对权限", "Access denied. Check permissions with the owner."),
          timeout:t("已超时，请缩小查询范围", "Timed out. Narrow the query."),
          component_missing:t("系统组件不可用", "System component unavailable"),
          unsupported:t("当前系统不支持", "Unsupported on this system"),
          result_too_large:t("结果过大，请缩小查询范围", "Result too large. Narrow the query.")
        }[task.reason] || t("失败，请检查采集条件", "Failed. Check collection conditions.");
        const stateLabel = {running:t("进行中", "Running"), completed:t("已完成", "Completed"), failed:failure,
          cancelled:t("任务已停止", "Task stopped"), cancelling:t("已请求取消，等待停止", "Cancellation requested, waiting for task to stop")};
        row.textContent = "#" + task.id + " " + label + "　" + stateLabel[task.state];
        if (task.state === "running") {
          const btn = document.createElement("button");
          btn.textContent = t("取消", "Cancel");
          btn.onclick = () => act("cancel", {id:task.id});
          row.append(btn);
        }
        $("tasks").prepend(row);
      }
    }
  }
  document.querySelector("main").hidden = false;
  const titleState = phase + (state.preview ? "-preview" : "");
  if (title.dataset.phase && title.dataset.phase !== titleState && document.activeElement !== $("language")) title.focus();
  title.dataset.phase = titleState;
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
    if (!data.ok && data.state.phase !== "idle") $("error").textContent = t("操作未生效，请检查网络、会话状态或确认词。", "Action failed. Check the network, session or confirmation phrase.");
    render(data, action);
  } catch {
    ended = true;
    document.querySelector("main").hidden = true;
    $("language").disabled = true;
    $("badge").textContent = t("页面已失效", "Page expired");
    $("footer").textContent = t("无法连接本机程序。请关闭此页并重新启动 MendLAN。", "Cannot reach the local app. Close this page and restart MendLAN.");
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
    $("copy").textContent = t("已复制", "Copied");
    setTimeout(() => $("copy").textContent = t("复制连接命令", "Copy join command"), 1800);
  } catch { $("error").textContent = t("请手动复制连接地址。", "Copy the address manually."); }
};
$("allowAi").onclick = () => act("allow_ai");
$("denyAi").onclick = () => act("deny_ai");
$("stop").onclick = () => act("stop");
$("pair").onclick = () => act("pair", {code:$("code").textContent});
$("deny").onclick = () => act("deny", {ticket});
$("approve").onclick = () => {
  const phrase = $("phrase").value;
  if (/^RUN (ADMIN )?[0-9]+$/.test(phrase)) act("approve", {ticket, phrase});
  else $("error").textContent = t("请按提示输入完整确认词。", "Enter the complete confirmation phrase.");
};
addEventListener("pagehide", () => { if (token) post("exit"); });
const captions = Array.from(document.querySelectorAll("[data-en]"), node => [node, node.textContent]);
$("language").onchange = () => {
  document.documentElement.lang = $("language").value;
  for (const [node, zh] of captions) node.textContent = t(zh, node.dataset.en);
  document.title = t("MendLAN 现场协助", "MendLAN support");
  $("meter").setAttribute("aria-label", t("体检进度", "Checkup progress"));
  $("phrase").setAttribute("aria-label", t("审批确认词", "Confirmation phrase"));
  $("error").textContent = $("checks").textContent = "";
  previousTasks = undefined;
  if (!ended) act("state");
};
act("state");
setInterval(() => act("state"), 800);
