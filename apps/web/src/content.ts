import type { Lang } from "./siteConfig";

export type PreviewTabId =
  | "overview"
  | "memory"
  | "models"
  | "devices"
  | "playground"
  | "settings";

export type QuickstartTabId = "curl" | "python" | "mcp";

export interface SiteContent {
  nav: {
    features: string;
    preview: string;
    privacy: string;
    pricing: string;
    faq: string;
    download: string;
    github: string;
  };
  hero: {
    badge: string;
    title: string;
    subtitle: string;
    primaryCta: string;
    secondaryCta: string;
    requirements: string;
    gatekeeperNote: string;
    gatekeeperCmd: string;
    copy: string;
    copied: string;
  };
  features: {
    eyebrow: string;
    title: string;
    subtitle: string;
    cards: Array<{
      id: "compute" | "memory" | "family";
      title: string;
      eyebrow: string;
      description: string;
    }>;
    comparisonTitle: string;
    comparisonHeaders: [string, string, string, string];
    comparisonRows: Array<[string, string, string, string]>;
  };
  preview: {
    eyebrow: string;
    title: string;
    subtitle: string;
    tabs: Array<{
      id: PreviewTabId;
      label: string;
      caption: string;
      lightSrc: string;
      darkSrc: string;
      pills: string[];
    }>;
    quickstartTitle: string;
    quickstartSubtitle: string;
    quickstartTabs: Array<{
      id: QuickstartTabId;
      label: string;
      code: string;
    }>;
  };
  privacy: {
    eyebrow: string;
    title: string;
    subtitle: string;
    items: Array<{
      id: "local" | "redact" | "telemetry" | "opensource";
      title: string;
      description: string;
    }>;
    linkLabel: string;
  };
  pricing: {
    eyebrow: string;
    title: string;
    subtitle: string;
    guaranteeBadge: string;
    compareToggleShow: string;
    compareToggleHide: string;
    tiers: {
      community: {
        name: string;
        tagline: string;
        price: { USD: string; CNY: string };
        period: string;
        cta: string;
        features: string[];
      };
      founding: {
        badge: string;
        name: string;
        tagline: string;
        price: { USD: string; CNY: string };
        originalPrice: { USD: string; CNY: string };
        period: string;
        scarcity: string;
        cta: string;
        features: string[];
      };
      team: {
        name: string;
        tagline: string;
        price: { USD: string; CNY: string };
        period: string;
        cta: string;
        features: string[];
      };
    };
    matrixHeaders: [string, string, string, string];
    matrixRows: Array<{
      category: string;
      community: string;
      family: string;
      team: string;
    }>;
  };
  faq: {
    eyebrow: string;
    title: string;
    items: Array<{ q: string; a: string }>;
  };
  modal: {
    foundingTitle: string;
    foundingSubtitle: string;
    teamTitle: string;
    teamSubtitle: string;
    checkoutBanner: string;
    checkoutCta: string;
    orJoinWaitlist: string;
    emailLabel: string;
    emailPlaceholder: string;
    emailError: string;
    hardwareLabel: string;
    hardwareOptions: string[];
    focusLabel: string;
    focusOptions: string[];
    noteLabel: string;
    notePlaceholder: string;
    submitFounding: string;
    submitTeam: string;
    submitting: string;
    submitError: string;
    refundNote: string;
    successTitle: string;
    successEndpoint: string;
    successLocal: string;
    openDiscussionsCta: string;
    emailFallbackCta: string;
    copySummaryCta: string;
    summaryCopied: string;
    doneCta: string;
  };
  footer: {
    tagline: string;
    links: {
      github: string;
      discussions: string;
      docs: string;
      privacy: string;
      roadmap: string;
      changelog: string;
    };
    license: string;
  };
}

export const CONTENT: Record<Lang, SiteContent> = {
  en: {
    nav: {
      features: "Features",
      preview: "Preview",
      privacy: "Privacy",
      pricing: "Pricing",
      faq: "FAQ",
      download: "Download",
      github: "GitHub",
    },
    hero: {
      badge: "Open Source · Apple Silicon · v0.6.0",
      title: "The private AI brain for your home.",
      subtitle:
        "One Mac runs all your local models, remembers your household context, and serves a personal AI to every device — zero cloud bills, zero data leaving home.",
      primaryCta: "Download for Mac (Free)",
      secondaryCta: "Reserve Founding Family ($49)",
      requirements: "macOS 14+ · Apple Silicon (M1 or newer) · MIT / Apache-2.0 core",
      gatekeeperNote:
        "Pre-1.0 builds are ad-hoc signed. If macOS warns the app cannot be opened, run once:",
      gatekeeperCmd: "xattr -dr com.apple.quarantine /Applications/UnifyMem.app",
      copy: "Copy",
      copied: "Copied",
    },
    features: {
      eyebrow: "Why UnifyMem",
      title: "Built to stay out of your way — and keep your Mac fast.",
      subtitle:
        "Stop juggling local runtimes, out-of-memory crashes, and fragmented chat histories. UnifyMem turns your Mac into one calm, unified control plane.",
      cards: [
        {
          id: "compute",
          eyebrow: "Compute Control",
          title: "One control plane for every engine",
          description:
            "Bring Ollama, oMLX, LM Studio, llama-server, MLX, ComfyUI, and whisper-server behind a single endpoint (127.0.0.1:11435) with real unified-memory budgets and LRU eviction.",
        },
        {
          id: "memory",
          eyebrow: "Global Memory",
          title: "Memory that follows every tool",
          description:
            "Local SQLite FTS5 + vector hybrid search captures notes, files, chats, and opt-in screen OCR — exposed straight to Cursor, Claude Desktop, and any agent over MCP.",
        },
        {
          id: "family",
          eyebrow: "Home Context Hub",
          title: "From solo workstation to family brain",
          description:
            "Pool a second Mac over Thunderbolt, LAN, or Tailscale today — and grow into encrypted family spaces, document vaults, and iPhone / Siri access on our v0.7–v1.0 roadmap.",
        },
      ],
      comparisonTitle: "How UnifyMem compares",
      comparisonHeaders: [
        "Capability",
        "UnifyMem",
        "Ollama / LM Studio alone",
        "Cloud AI Assistants",
      ],
      comparisonRows: [
        ["Unified memory budget, pinning & LRU eviction", "Included", "Manual / partial", "N/A"],
        ["Single gateway across chat, voice, image & video", "Included", "Single engine", "Cloud only"],
        ["Multi-Mac pooling (Thunderbolt / LAN / Tailscale)", "Included", "—", "—"],
        ["Local global memory (FTS5 + vectors) + MCP", "Included", "—", "Cloud-stored"],
        ["Data residency & telemetry", "100% local · Zero telemetry", "Local", "External servers"],
      ],
    },
    preview: {
      eyebrow: "Native macOS Craft",
      title: "Designed like it shipped with macOS.",
      subtitle:
        "Light-first Apple-style interface with automatic Dark Mode, translucent sidebar navigation, ⌘K command palette, and real-time telemetry.",
      tabs: [
        {
          id: "overview",
          label: "Overview",
          caption:
            "Unified memory pressure, cluster summary, active models, and today's context brief at a glance.",
          lightSrc: "/screenshots/overview-light.png",
          darkSrc: "/screenshots/overview-dark.png",
          pills: ["Live telemetry", "Profiles", "Today's brief"],
        },
        {
          id: "memory",
          label: "Memory",
          caption:
            "Hybrid search timeline, Ask Memory, pinned facts, open loops, and daily digest — stored solely on your Mac.",
          lightSrc: "/screenshots/memory-light.png",
          darkSrc: "/screenshots/memory-dark.png",
          pills: ["SQLite FTS5 + vectors", "Secret redaction", "MCP server"],
        },
        {
          id: "models",
          label: "Models",
          caption:
            "Discover, pin, load, unload, and inspect models, engines, disk assets, and managed workers in one place.",
          lightSrc: "/screenshots/models-light.png",
          darkSrc: "/screenshots/models-light.png",
          pills: ["Multi-engine", "LRU eviction", "Duplicate asset scan"],
        },
        {
          id: "devices",
          label: "Devices",
          caption:
            "Pool unified memory across multiple Macs over Thunderbolt, LAN, or Tailscale with automatic node routing.",
          lightSrc: "/screenshots/devices-light.png",
          darkSrc: "/screenshots/devices-light.png",
          pills: ["Multi-Mac cluster", "Node pinning", "Peer offload"],
        },
        {
          id: "playground",
          label: "Playground",
          caption:
            "Test streaming chat, vision, speech-to-text, text-to-speech, image, and video aliases right inside the app.",
          lightSrc: "/screenshots/playground-light.png",
          darkSrc: "/screenshots/playground-light.png",
          pills: ["Multimodal", "Stable aliases", "Streaming SSE"],
        },
        {
          id: "settings",
          label: "Settings",
          caption:
            "Unified controls for appearance, model routing, gateway authentication, privacy rules, MCP, and upcoming Family spaces.",
          lightSrc: "/screenshots/settings-light.png",
          darkSrc: "/screenshots/settings-light.png",
          pills: ["Light / Dark / Auto", "Keychain secrets", "Family v0.7 ready"],
        },
      ],
      quickstartTitle: "Up and running in 60 seconds",
      quickstartSubtitle:
        "Point any OpenAI-compatible client or MCP agent at your local UnifyMem gateway.",
      quickstartTabs: [
        {
          id: "curl",
          label: "curl",
          code: `curl http://127.0.0.1:11435/v1/chat/completions \\
  -H "Content-Type: application/json" \\
  -H "X-UnifyMem-Memory: auto" \\
  -d '{
    "model": "fast",
    "messages": [{"role": "user", "content": "Summarise my day in one sentence."}],
    "stream": true
  }'`,
        },
        {
          id: "python",
          label: "Python",
          code: `from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:11435/v1", api_key="unifymem")
reply = client.chat.completions.create(
    model="coder",
    messages=[{"role": "user", "content": "Review this Rust trait design"}],
)
print(reply.choices[0].message.content)`,
        },
        {
          id: "mcp",
          label: "Cursor MCP",
          code: `// ~/.cursor/mcp.json
{
  "mcpServers": {
    "unifymem": {
      "url": "http://127.0.0.1:11435/mcp"
    }
  }
}`,
        },
      ],
    },
    privacy: {
      eyebrow: "Privacy Promise",
      title: "Private by architecture, not just by policy.",
      subtitle:
        "Every design decision assumes your home memories, documents, and API keys belong strictly on hardware you physically control.",
      items: [
        {
          id: "local",
          title: "100% Local-First",
          description:
            "The gateway binds to 127.0.0.1 by default. Multi-Mac peers communicate strictly over private links you configure — never exposed to the public internet.",
        },
        {
          id: "redact",
          title: "Redact Before Store",
          description:
            "API keys, bearer tokens, JWTs, PEM keys, .env secrets, and card-like numbers are replaced with [REDACTED:<type>] before anything enters SQLite.",
        },
        {
          id: "telemetry",
          title: "Zero Telemetry & Offline Keys",
          description:
            "No analytics, no cloud sync, no phone-home checks. Paid editions use offline Ed25519 signed license keys verified purely on your Mac.",
        },
        {
          id: "opensource",
          title: "Open-Source Core",
          description:
            "The control plane, memory engine, adapters, and MCP server are dual-licensed MIT OR Apache-2.0 so you can inspect every line before trusting it.",
        },
      ],
      linkLabel: "Read our full privacy architecture",
    },
    pricing: {
      eyebrow: "Open-Core Pricing",
      title: "Free forever for your Mac. Built to sustain the family hub.",
      subtitle:
        "The single-Mac developer & memory core stays permanently open source. Paid editions fund signed releases, multi-member encryption, and native iPhone/iPad apps.",
      guaranteeBadge: "Founding Guarantee: Full unconditional refund until 30 days after v0.9 ships",
      compareToggleShow: "Compare Community vs Family vs Team (v0.7–v1.0)",
      compareToggleHide: "Hide detailed feature matrix",
      tiers: {
        community: {
          name: "Community",
          tagline: "Full local control plane & MCP memory core for one Mac.",
          price: { USD: "$0", CNY: "¥0" },
          period: "forever · MIT / Apache-2.0",
          cta: "Download DMG",
          features: [
            "Multi-engine control (Ollama, oMLX, LM Studio, MLX, ComfyUI)",
            "Unified memory budgets, pinning & LRU eviction",
            "Multimodal OpenAI-compatible gateway (:11435)",
            "Personal SQLite FTS5 + vector memory & MCP server",
            "Up to 2 Macs in cluster (manual setup)",
          ],
        },
        founding: {
          badge: "Limited · 100 Founding Spots",
          name: "Founding Family",
          tagline: "Lock in v0.7–v1.0 Family & Pro editions before public launch.",
          price: { USD: "$49", CNY: "¥299" },
          originalPrice: { USD: "$69/yr", CNY: "¥368/yr" },
          period: "one-time · lifetime v1.x updates",
          scarcity: "Early-bird offer · No recurring fees for v1.x",
          cta: "Reserve Founding Spot",
          features: [
            "Everything in Community + signed, notarized auto-updates",
            "Up to 6 family members: private, shared & kids spaces",
            "Per-member SQLCipher encryption & device pairing",
            "EventKit calendar, document expiry vault & photo indexing",
            "Native iPhone / iPad companion app & Siri shortcuts (v0.9)",
            "Morning family briefings & private founders' group",
          ],
        },
        team: {
          name: "Studio / Team",
          tagline: "Self-hosted AI knowledge hub for 3–20 person studios & offices.",
          price: { USD: "$29", CNY: "¥168" },
          period: "per seat / month · Early Access",
          cta: "Join Team Waitlist",
          features: [
            "Unlimited cluster nodes & role-isolated compute pools",
            "Department / project spaces with fine-grained RBAC",
            "Exportable compliance audit logs & centralized config",
            "Team connectors (NAS docs, Notion, Slack / Lark bridge)",
            "Priority support, onboarding & invoicing",
          ],
        },
      },
      matrixHeaders: ["Module", "Community", "Family / Pro", "Studio / Team"],
      matrixRows: [
        {
          category: "Compute hub & gateway (v0.1–v0.6)",
          community: "Full open-source",
          family: "+ Signed & auto-update",
          team: "+ Silent deploy pkg",
        },
        {
          category: "Multi-Mac cluster",
          community: "Up to 2 Macs",
          family: "Unlimited + load balancing",
          team: "Role-isolated pools",
        },
        {
          category: "Members & spaces (v0.7)",
          community: "Single user",
          family: "Up to 6 + SQLCipher",
          team: "Unlimited + RBAC & audit",
        },
        {
          category: "Context sources (v0.8)",
          community: "Notes, files, opt-in OCR",
          family: "+ Calendar, Vault, Photos, HomeKit",
          team: "+ Team knowledge connectors",
        },
        {
          category: "Cross-device access (v0.9)",
          community: "Mac app + API / MCP",
          family: "+ iPhone / iPad, Siri, remote link",
          team: "+ Team web & chat bots",
        },
        {
          category: "Proactive workflows (v1.0)",
          community: "Manual digest & brief",
          family: "Morning briefs & approvals",
          team: "Team reports & approval flows",
        },
      ],
    },
    faq: {
      eyebrow: "FAQ",
      title: "Common questions",
      items: [
        {
          q: "How is UnifyMem different from using Ollama or LM Studio directly?",
          a: "Ollama and LM Studio are great individual runtimes. UnifyMem sits one layer above them: it watches real Apple Silicon unified memory across every engine, prevents swap storms with budgets and LRU eviction, exposes a single multimodal OpenAI endpoint, and layers a local MCP memory hub on top.",
        },
        {
          q: "Will the open-source edition ever become closed or paywalled?",
          a: "No. The single-Mac compute hub, memory core, adapters, and MCP server are dual-licensed MIT OR Apache-2.0 and will stay permanently open source. Paid editions live in separate add-on packages focused on multi-member encryption, household sources, native iOS/iPadOS apps, and team governance.",
        },
        {
          q: "What Mac hardware do I need?",
          a: "Any Apple Silicon Mac (M1 or newer) running macOS 14 Sonoma or later. 16 GB works comfortably for fast 7B–14B models and memory indexing; 32–128 GB (or a dual-Mac cluster) lets you keep large coding, vision, and media models resident simultaneously.",
        },
        {
          q: "Do paid licenses require an internet connection?",
          a: "No. Paid editions use offline Ed25519 cryptographically signed license keys verified purely on your Mac, keeping our zero-telemetry promise intact even in air-gapped networks.",
        },
        {
          q: "How does the Founding Family refund guarantee work?",
          a: "You can request an unconditional full refund at any time before v0.9 (the native iPhone/iPad companion) launches, and for 30 full days after it ships — zero questions asked.",
        },
      ],
    },
    modal: {
      foundingTitle: "Reserve Founding Family",
      foundingSubtitle:
        "Lock in $49 / ¥299 one-time for v0.7–v1.0 (regularly $69/yr). Only 100 founding spots.",
      teamTitle: "Join Studio / Team Waitlist",
      teamSubtitle:
        "Get early access to self-hosted team spaces, RBAC, audit logs, and priority deployment.",
      checkoutBanner: "Direct checkout is open via our merchant-of-record:",
      checkoutCta: "Continue to Checkout",
      orJoinWaitlist: "Or leave your email for launch updates & roadmap voting:",
      emailLabel: "Email address",
      emailPlaceholder: "you@domain.com",
      emailError: "Please enter a valid email address.",
      hardwareLabel: "Your Mac setup",
      hardwareOptions: [
        "Single Apple Silicon Mac",
        "Dual-Mac / Thunderbolt cluster",
        "Studio / Office Mac fleet (3+)",
      ],
      focusLabel: "Feature you want most",
      focusOptions: [
        "iPhone / iPad + Siri companion",
        "Family spaces & document expiry vault",
        "Multi-Mac cluster & developer MCP memory",
        "Team knowledge hub & audit logs",
      ],
      noteLabel: "Optional note",
      notePlaceholder: "Tell us your memory size, engines, or dream workflow…",
      submitFounding: "Reserve My Founding Spot",
      submitTeam: "Request Early Access",
      submitting: "Saving…",
      submitError: "Something went wrong while sending your request. Please try again or use Discussions.",
      refundNote: "No payment is charged here unless you proceed to checkout. Unconditional refund until 30 days after v0.9 ships.",
      successTitle: "You're on the list!",
      successEndpoint:
        "Thanks — we've saved your reservation and will email you when Founding builds open.",
      successLocal:
        "No waitlist webhook is connected on this static build yet, so your spot is saved locally in this browser. Share your interest via GitHub Discussions or copy your reservation note below.",
      openDiscussionsCta: "Open GitHub Discussions",
      emailFallbackCta: "Send via Email",
      copySummaryCta: "Copy Reservation Note",
      summaryCopied: "Copied!",
      doneCta: "Done",
    },
    footer: {
      tagline: "The private AI brain for your home.",
      links: {
        github: "GitHub",
        discussions: "Discussions",
        docs: "Docs",
        privacy: "Privacy",
        roadmap: "Roadmap",
        changelog: "Changelog",
      },
      license: "Dual-licensed under MIT OR Apache-2.0 · Built for Apple Silicon",
    },
  },
  zh: {
    nav: {
      features: "核心亮点",
      preview: "界面预览",
      privacy: "隐私承诺",
      pricing: "定价方案",
      faq: "常见问题",
      download: "免费下载",
      github: "GitHub",
    },
    hero: {
      badge: "开源内核 · Apple Silicon · v0.6.0",
      title: "运行在家里那台 Mac 上的私有 AI 大脑。",
      subtitle:
        "一台 Mac 统一管住全屋本地模型，记住你的长期上下文，让电脑与手机随时用上真正懂你的私有 AI —— 零 Token 账单，数据永不出家门。",
      primaryCta: "免费下载 macOS 版",
      secondaryCta: "锁定创始家庭版（¥299）",
      requirements: "macOS 14+ · Apple Silicon（M1 及以上）· MIT / Apache-2.0 开源内核",
      gatekeeperNote: "1.0 前版本采用 ad-hoc 签名；若 macOS 提示无法打开，请在终端执行一次：",
      gatekeeperCmd: "xattr -dr com.apple.quarantine /Applications/UnifyMem.app",
      copy: "复制",
      copied: "已复制",
    },
    features: {
      eyebrow: "为什么是 UnifyMem",
      title: "把算力管顺、把记忆留住，让 Mac 始终流畅。",
      subtitle:
        "不用再在多个本地引擎之间来回切换、担心内存爆掉或上下文碎片化。UnifyMem 为你的 Mac 提供一个安静、统一的 AI 控制平面。",
      cards: [
        {
          id: "compute",
          eyebrow: "统一算力调度",
          title: "一个控制平面纳管所有引擎",
          description:
            "将 Ollama、oMLX、LM Studio、llama-server、MLX、ComfyUI 与 whisper-server 收拢到同一个本地网关（127.0.0.1:11435），按统一内存水位智能加载与回收。",
        },
        {
          id: "memory",
          eyebrow: "全局记忆中枢",
          title: "跨工具延续的本地记忆",
          description:
            "基于 SQLite FTS5 + 向量混合检索，沉淀笔记、文件、对话与可选屏幕 OCR；通过标准 MCP 协议无缝接入 Cursor、Claude Desktop 等任意 Agent。",
        },
        {
          id: "family",
          eyebrow: "家庭上下文中枢",
          title: "从个人极客工具，长成全家私有大脑",
          description:
            "今天就能通过雷电 / 局域网 / Tailscale 池化多台 Mac；沿着 v0.7–v1.0 路线图，持续演进为家庭成员加密空间、文档保险箱与 iPhone / Siri 随身入口。",
        },
      ],
      comparisonTitle: "与其他方案对比",
      comparisonHeaders: ["核心能力", "UnifyMem", "单独使用 Ollama / LM Studio", "云端 AI 助手"],
      comparisonRows: [
        ["统一内存预算、模型锁定与 LRU 自动回收", "原生支持", "手动 / 部分", "不适用"],
        ["单一网关纳管对话、语音、图像与视频", "原生支持", "单一引擎", "仅云端"],
        ["多 Mac 算力池化（雷电 / 局域网 / Tailscale）", "原生支持", "—", "—"],
        ["本地全局记忆（FTS5 + 向量）+ MCP", "原生支持", "—", "存于云端"],
        ["数据归属与遥测", "100% 本地 · 零遥测", "本地", "外部服务器"],
      ],
    },
    preview: {
      eyebrow: "原生 macOS 质感",
      title: "像 macOS 自带应用一样克制而顺手。",
      subtitle:
        "浅色优先的 Apple 风格界面，自动跟随系统深浅色，配备半透明侧边栏、⌘K 命令面板与实时统一内存遥测。",
      tabs: [
        {
          id: "overview",
          label: "总览",
          caption: "一眼掌握统一内存压力、多 Mac 集群状态、常驻模型与今日上下文简报。",
          lightSrc: "/screenshots/overview-light.png",
          darkSrc: "/screenshots/overview-dark.png",
          pills: ["实时遥测", "场景预设", "今日简报"],
        },
        {
          id: "memory",
          label: "全局记忆",
          caption: "混合检索时间线、向记忆提问、长期事实、待办事项与每日摘要 —— 数据只存在本机。",
          lightSrc: "/screenshots/memory-light.png",
          darkSrc: "/screenshots/memory-dark.png",
          pills: ["SQLite FTS5 + 向量", "入库前脱敏", "MCP 服务"],
        },
        {
          id: "models",
          label: "模型与引擎",
          caption: "集中发现、锁定、加载与卸载跨引擎模型，扫描磁盘重复权重并管理后台进程。",
          lightSrc: "/screenshots/models-light.png",
          darkSrc: "/screenshots/models-light.png",
          pills: ["多引擎纳管", "LRU 淘汰", "重复权重扫描"],
        },
        {
          id: "devices",
          label: "集群设备",
          caption: "通过雷电、局域网或 Tailscale 池化多台 Mac 统一内存，智能路由或指定节点执行。",
          lightSrc: "/screenshots/devices-light.png",
          darkSrc: "/screenshots/devices-light.png",
          pills: ["多 Mac 集群", "节点锁定", "后台任务卸载"],
        },
        {
          id: "playground",
          label: "演练场",
          caption: "在应用内直接测试流式对话、视觉、语音识别、语音合成、生图与视频别名。",
          lightSrc: "/screenshots/playground-light.png",
          darkSrc: "/screenshots/playground-light.png",
          pills: ["全模态", "稳定别名", "SSE 流式"],
        },
        {
          id: "settings",
          label: "设置",
          caption: "统一管理外观主题、路由别名、网关鉴权、隐私策略、MCP 与即将到来的家庭空间。",
          lightSrc: "/screenshots/settings-light.png",
          darkSrc: "/screenshots/settings-light.png",
          pills: ["浅色 / 深色 / 自动", "钥匙串密钥", "Family v0.7 预留"],
        },
      ],
      quickstartTitle: "60 秒接入你的工作流",
      quickstartSubtitle: "只需修改 Base URL 或添加一个 MCP 地址，立刻让现有工具用上本地模型与记忆。",
      quickstartTabs: [
        {
          id: "curl",
          label: "curl",
          code: `curl http://127.0.0.1:11435/v1/chat/completions \\
  -H "Content-Type: application/json" \\
  -H "X-UnifyMem-Memory: auto" \\
  -d '{
    "model": "fast",
    "messages": [{"role": "user", "content": "用一句话总结我今天的工作。"}],
    "stream": true
  }'`,
        },
        {
          id: "python",
          label: "Python",
          code: `from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:11435/v1", api_key="unifymem")
reply = client.chat.completions.create(
    model="coder",
    messages=[{"role": "user", "content": "帮我审查这段 Rust trait 设计"}],
)
print(reply.choices[0].message.content)`,
        },
        {
          id: "mcp",
          label: "Cursor MCP",
          code: `// ~/.cursor/mcp.json
{
  "mcpServers": {
    "unifymem": {
      "url": "http://127.0.0.1:11435/mcp"
    }
  }
}`,
        },
      ],
    },
    privacy: {
      eyebrow: "隐私承诺",
      title: "隐私来自架构设计，而非一纸声明。",
      subtitle: "我们默认你的家庭记忆、文档和 API Key 只能存在于你物理掌控的设备里。",
      items: [
        {
          id: "local",
          title: "100% 本地优先",
          description:
            "网关默认仅绑定 127.0.0.1；多 Mac 节点仅通过你配置的私有链路通信，绝不暴露至公网。",
        },
        {
          id: "redact",
          title: "入库前自动脱敏",
          description:
            "API Key、Bearer Token、JWT、PEM 私钥、.env 密钥及类银行卡号在写入 SQLite 前即替换为 [REDACTED:<type>]。",
        },
        {
          id: "telemetry",
          title: "零遥测与离线授权",
          description:
            "无埋点、无云端同步、无联网心跳。未来付费版采用 Ed25519 非对称离线签名授权码，断网也能正常验证。",
        },
        {
          id: "opensource",
          title: "核心代码全开源",
          description:
            "控制平面、记忆引擎、适配器与 MCP 服务采用 MIT / Apache-2.0 双协议开源，每一行都可审计。",
        },
      ],
      linkLabel: "阅读完整隐私架构说明",
    },
    pricing: {
      eyebrow: "Open-Core 定价",
      title: "个人单机永久开源免费，用合理订阅养活家庭中枢。",
      subtitle:
        "开发者与单机记忆内核永久开源；付费版支持官方签名公证、多成员独立加密与原生 iPhone / iPad 伴侣应用。",
      guaranteeBadge: "创始保障：v0.9 手机端正式发布后 30 天内随时无条件全额退款",
      compareToggleShow: "展开 Community / Family / Team 详细对比（v0.7–v1.0）",
      compareToggleHide: "收起详细功能矩阵",
      tiers: {
        community: {
          name: "Community 社区版",
          tagline: "单台 Mac 的完整本地算力控制平面与 MCP 记忆内核。",
          price: { USD: "$0", CNY: "¥0" },
          period: "永久免费 · MIT / Apache-2.0",
          cta: "下载 DMG",
          features: [
            "多引擎纳管（Ollama、oMLX、LM Studio、MLX、ComfyUI）",
            "统一内存预算、模型锁定与 LRU 自动回收",
            "多模态 OpenAI 兼容本地网关（:11435）",
            "本地 SQLite FTS5 + 向量记忆与 MCP 服务",
            "支持最多 2 台 Mac 集群（手动配置）",
          ],
        },
        founding: {
          badge: "限量 100 席 · 创始早鸟",
          name: "Founding Family 创始家庭版",
          tagline: "提前锁定 v0.7–v1.0 全部家庭与 Pro 能力。",
          price: { USD: "$49", CNY: "¥299" },
          originalPrice: { USD: "$69/年", CNY: "¥368/年" },
          period: "一次性买断 · 永久 v1.x 更新",
          scarcity: "早鸟限定 · v1.x 无持续年费",
          cta: "锁定创始席位",
          features: [
            "包含社区版全部功能 + Apple 签名公证与自动更新",
            "最多 6 位家庭成员：私密 / 共享 / 儿童空间",
            "成员级 SQLCipher 独立加密与扫码配对",
            "日历/提醒事项、保单账单文档保险箱与本地相册索引",
            "原生 iPhone / iPad 伴侣端与 Siri 快捷指令（v0.9）",
            "按成员晨间简报 + 专属创始内测群",
          ],
        },
        team: {
          name: "Studio / Team 团队版",
          tagline: "面向 3–20 人工作室与研发团队的内网私有知识中枢。",
          price: { USD: "$29", CNY: "¥168" },
          period: "每席位 / 月 · 抢先体验",
          cta: "加入团队候补",
          features: [
            "不限集群节点与按角色隔离的算力池",
            "部门 / 项目空间与细粒度 RBAC 权限",
            "可导出合规审计日志与集中配置模板",
            "团队连接器（NAS 文档库、Notion、飞书/Slack 桥接）",
            "优先技术支持、部署协助与合规发票",
          ],
        },
      },
      matrixHeaders: ["能力模块", "Community 社区版", "Family / Pro 家庭版", "Studio / Team 团队版"],
      matrixRows: [
        {
          category: "算力中枢与网关（v0.1–v0.6）",
          community: "完整开源",
          family: "+ 签名公证自动更新",
          team: "+ 静默部署包",
        },
        {
          category: "多 Mac 集群",
          community: "最多 2 台 Mac",
          family: "不限节点 + 智能负载均衡",
          team: "按角色隔离算力池",
        },
        {
          category: "成员与空间（v0.7）",
          community: "单用户个人空间",
          family: "最多 6 人 + SQLCipher 加密",
          team: "不限成员 + RBAC 与审计",
        },
        {
          category: "上下文数据源（v0.8）",
          community: "笔记、文件、可选 OCR",
          family: "+ 日历、保险箱、相册、HomeKit",
          team: "+ 团队知识库连接器",
        },
        {
          category: "全屋跨设备接入（v0.9）",
          community: "Mac 端 + API / MCP",
          family: "+ iPhone / iPad、Siri、安全穿透",
          team: "+ 团队 Web 与 IM 机器人",
        },
        {
          category: "主动工作流（v1.0）",
          community: "手动生成摘要与简报",
          family: "晨间简报与审批执行",
          team: "团队日报与审批流",
        },
      ],
    },
    faq: {
      eyebrow: "常见问题",
      title: "你可能关心的几个问题",
      items: [
        {
          q: "和直接用 Ollama 或 LM Studio 有什么区别？",
          a: "Ollama 与 LM Studio 是非常出色的底层推理引擎。UnifyMem 位于它们之上：统一监控 Apple Silicon 的真实物理内存，按预算自动加载与回收防止爆内存，提供单一多模态 OpenAI 网关，并在本地叠加可跨工具复用的 MCP 记忆中枢。",
        },
        {
          q: "开源版以后会不会突然闭源或开始收费？",
          a: "不会。单机算力中枢、记忆内核、引擎适配器与 MCP 服务采用 MIT / Apache-2.0 双协议，永久保持开源。未来付费版将独立拆分仓库，专注于多成员加密、家庭数据源、原生 iOS/iPadOS 应用与团队治理能力。",
        },
        {
          q: "我的 Mac 需要多大内存才能用？",
          a: "任何运行 macOS 14+ 的 Apple Silicon Mac（M1 及以上）均可使用。16 GB 适合日常 7B–14B 模型与记忆检索；32–128 GB 或双 Mac 集群可以同时常驻大型代码、视觉与媒体模型。",
        },
        {
          q: "付费授权需要一直联网验证吗？",
          a: "不需要。商业版采用 Ed25519 非对称离线签名授权码，纯本地验证，断网环境照常运行，严格坚守零遥测原则。",
        },
        {
          q: "创始家庭版的退款保障怎么兑现？",
          a: "在 v0.9（原生 iPhone / iPad 伴侣端）正式发布前，以及发布后的 30 天内，任何时候觉得不满意都可以申请无条件全额退款。",
        },
      ],
    },
    modal: {
      foundingTitle: "锁定创始家庭版",
      foundingSubtitle: "早鸟 ¥299 / $49 一次性买断 v0.7–v1.0（原价 ¥368/年），限量 100 席。",
      teamTitle: "加入团队版候补名单",
      teamSubtitle: "抢先体验内网团队空间、RBAC 权限、合规审计日志与优先部署支持。",
      checkoutBanner: "已开通在线收款通道：",
      checkoutCta: "前往安全结算",
      orJoinWaitlist: "也可以留下邮箱，订阅发版进度与路线图投票：",
      emailLabel: "联系邮箱",
      emailPlaceholder: "you@domain.com",
      emailError: "请输入有效的邮箱地址。",
      hardwareLabel: "你的 Mac 设备配置",
      hardwareOptions: [
        "单台 Apple Silicon Mac",
        "双 Mac / 雷电集群",
        "工作室 / 办公多机（3 台及以上）",
      ],
      focusLabel: "你最期待的能力",
      focusOptions: [
        "iPhone / iPad 伴侣端 + Siri 语音",
        "家庭多成员空间与保单账单保险箱",
        "多 Mac 集群与开发者 MCP 全局记忆",
        "团队共享知识库与权限审计",
      ],
      noteLabel: "备注（选填）",
      notePlaceholder: "告诉我们你的内存容量、常用引擎或理想场景…",
      submitFounding: "锁定我的创始席位",
      submitTeam: "申请抢先体验",
      submitting: "正在提交…",
      submitError: "提交失败，请稍后重试或通过 GitHub Discussions 联系我们。",
      refundNote: "除非主动前往结算，本表单不会立即扣款。v0.9 手机端上线后 30 天内支持无条件全额退款。",
      successTitle: "已为你登记！",
      successEndpoint: "感谢支持！我们已收到你的预约信息，新版本开放时将第一时间通过邮件通知你。",
      successLocal:
        "当前静态站点尚未绑定后端收集接口，你的预约已暂存在本机浏览器。你可以通过下方按钮前往 GitHub Discussions 留言，或复制预约摘要发送给我们。",
      openDiscussionsCta: "前往 GitHub Discussions",
      emailFallbackCta: "通过邮件发送",
      copySummaryCta: "复制预约信息",
      summaryCopied: "已复制！",
      doneCta: "完成",
    },
    footer: {
      tagline: "运行在家里那台 Mac 上的私有 AI 大脑。",
      links: {
        github: "GitHub",
        discussions: "Discussions",
        docs: "文档",
        privacy: "隐私",
        roadmap: "路线图",
        changelog: "更新日志",
      },
      license: "MIT / Apache-2.0 双协议开源 · 专为 Apple Silicon 打造",
    },
  },
};
