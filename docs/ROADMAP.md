# Roadmap — towards a Home Context Hub

> **UnifyMem — the private AI brain that runs on the Mac at home.**
> It manages the household's compute, remembers the household's context, and offers an AI that *knows this home* to every device and every family member. Data never leaves the house.

## Where we are

| Stage | Problem solved | Status |
| :--- | :--- | :--- |
| Compute hub | Multiple engines, unified memory, multi-Mac cluster, one multimodal API | ✅ v0.1 – v0.4 |
| Personal memory | Screen / chat / files / voice → local memory, global brief, MCP | ✅ v0.5 |
| **Home Context Hub** | Multiple members, private and shared spaces, household data sources, every device | 🎯 v0.6 – v1.0 |

Compared with single-user memory tools, UnifyMem differs in three ways:

1. **Brings its own compute** — models and memory run on the same hub, no cloud dependency.
2. **Built for families** — one deployment serves several members, each with a private space plus shared spaces.
3. **Open to every device** — OpenAI-compatible API, MCP, and (planned) iOS and Siri entry points.

## Milestones

| Version | Theme | Key deliverables |
| :--- | :--- | :--- |
| **v0.6** | Ready to ship | Apple-style UI redesign, first-run onboarding, unified settings, GitHub release kit (README screenshots, CI, contributing guide) |
| v0.7 | Family members | Members, roles, three kinds of space, per-member encryption, device tokens, audit log |
| v0.8 | Family sources | Calendar & reminders, household document vault, photo understanding, Home Assistant |
| v0.9 | Every device | iOS companion app, Siri shortcuts, home web client, chat-bot bridge |
| v1.0 | Proactive home brain | Morning briefings, family to-do hub, approval-gated automations, plugin SDK, signing, notarization and auto-update |

## Target architecture

```mermaid
flowchart TB
    subgraph Access["5. Access: every device"]
        A1["Mac app and menu bar"]
        A2["iPhone / iPad companion"]
        A3["Siri and Shortcuts"]
        A4["Home web client (LAN / Tailscale)"]
        A5["MCP and OpenAI API"]
        A6["Chat-bot bridge"]
    end
    subgraph Family["3. Family layer"]
        F1["Members and roles: parent / child / guest"]
        F2["Private + shared family spaces"]
        F3["Device pairing, permissions, audit log"]
    end
    subgraph Sources["4. Context sources"]
        S1["Calendar and reminders"]
        S2["On-device photo understanding"]
        S3["Household documents"]
        S4["Home Assistant / HomeKit"]
        S5["Notes, Obsidian, voice memos"]
        S6["Screen and chats (v0.5)"]
    end
    Memory["2. Memory: SQLite FTS5 + vectors, encrypted per member"]
    Compute["1. Compute: multiple engines + unified memory + multi-Mac cluster"]
    Access --> Family --> Memory
    Sources --> Memory
    Memory --> Compute
```

## Planned capabilities

### 1. Family members and privacy (foundation — first)
- **Member profiles** with preferences, default models and individual API keys / device tokens.
- **Three kinds of space:** 🔒 private (owner only), 👪 family shared (all members), 🧒 kids (managed by parents).
- **Roles:** parents manage settings and kids' spaces; children use assigned models with content filters; guests get temporary Q&A only.
- **Encryption and audit:** each member's partition encrypted separately (SQLCipher + Keychain); a log of who queried which memories and when; export and deletion only by the owner.
- **Backup** to a NAS or Time Machine, with encrypted export.

### 2. Household context sources
- **Calendar & reminders** via EventKit, distilled into "this week at home".
- **Household document vault:** photograph or drop in insurance policies, bills, warranties and health reports; Apple Vision OCR extracts due dates, amounts and contacts, with reminders before expiry.
- **Photo memory:** local captions and indexing ("beach photos from last summer"); face recognition off by default.
- **Smart home:** Home Assistant / HomeKit state ("is any door unlocked?") and automation suggestions.
- **Voice memos** from iPhone or HomePod, transcribed into family memory.

### 3. Proactive services
- **Morning family briefing** per member: schedule, to-dos, weather and household matters.
- **Family to-do hub:** bills, appointments, school notices and renewals pulled from all sources.
- **Household Q&A:** "When was the car last serviced?", "What's our kid's shoe size?" (sensitive items require verification).
- **Kids' learning assistant** with parent-configured models, time limits and content policy.
- **Elder care:** medication reminders, check-ins and anomaly alerts — only with the person's consent.
- **Approval-gated agent automation:** the AI drafts (an itinerary, an email); a parent approves before anything executes.

### 4. Whole-home access
- **iPhone / iPad companion** (SwiftUI): pair by QR code, connect over LAN or Tailscale.
- **App Intents / Siri:** "Hey Siri, ask the home brain…"
- **Home web client** for devices without the app (TVs, old tablets).
- **Chat-bot bridge** for messaging apps.

## Open source and sustainability

- **Open core (MIT OR Apache-2.0):** compute hub, memory core, MCP, single-machine UI.
- **Possible optional Family / Pro edition:** multi-member encrypted partitions, iOS companion, smart document extraction, secure remote relay, auto-update channel.

Ideas and feedback are welcome — open a [feature request](https://github.com/Jacquesxu666/UnifyMem/issues/new?template=feature_request.yml).
