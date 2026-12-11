// Headless tests of the Overview's calendar card and its typed wrapper
// (ADR-064). The Rust side is Tauri's IPC mock, playing the calendar of
// src-tauri/src/calendar/ for the cases used here.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, tick, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import CalendarCard from "./CalendarCard.svelte";
import {
  CALENDAR_DELETE_EVENT,
  CALENDAR_EVENTS,
  CALENDAR_LINK,
  CALENDAR_SAVE_EVENT,
  CALENDAR_STATUS,
  CALENDAR_UNLINK,
  addDays,
  dayRange,
  draftOf,
  formFor,
  parseCalendarStatus,
  rfc3339,
  type CalendarEvent,
  type CalendarStatus,
} from "./calendar";

function status(overrides: Partial<CalendarStatus> = {}): CalendarStatus {
  return {
    enabled: true,
    configured: true,
    email: null,
    linkedAtMs: null,
    linking: false,
    needsRelink: false,
    syncsFromMs: 1_799_539_200_000,
    storageError: null,
    ...overrides,
  };
}

function event(overrides: Partial<CalendarEvent> = {}): CalendarEvent {
  return {
    id: "e1",
    calendarId: "me@example.com",
    etag: '"1"',
    summary: "Stand-up",
    location: "Room 2",
    description: "",
    allDay: false,
    start: rfc3339(new Date(2026, 11, 11, 9, 0)),
    end: rfc3339(new Date(2026, 11, 11, 9, 15)),
    htmlLink: null,
    recurring: false,
    editable: true,
    ...overrides,
  };
}

let current: CalendarStatus;
let events: CalendarEvent[];
let calls: { cmd: string; payload: unknown }[];
let card: ReturnType<typeof mount> | undefined;

function backend(cmd: string, payload: unknown): unknown {
  calls.push({ cmd, payload });
  switch (cmd) {
    case CALENDAR_STATUS:
      return current;
    case CALENDAR_LINK:
      current = status({ email: "me@example.com", linkedAtMs: 1 });
      return current;
    case CALENDAR_UNLINK:
      current = status();
      return current;
    case CALENDAR_EVENTS:
      return {
        calendars: [{ id: "me@example.com", name: "Me", color: "#4986e7", writable: true, primary: true }],
        events,
        failed: [],
      };
    case CALENDAR_SAVE_EVENT: {
      const { draft } = payload as { draft: { summary: string; start: string; end: string; allDay: boolean } };
      const saved = event({ id: "e2", summary: draft.summary, start: draft.start, end: draft.end, allDay: draft.allDay });
      events = [...events, saved];
      return saved;
    }
    case CALENDAR_DELETE_EVENT:
      events = events.filter((e) => e.id !== (payload as { eventId: string }).eventId);
      return null;
    default:
      return null;
  }
}

async function settle(): Promise<void> {
  for (let i = 0; i < 6; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

function button(name: string): HTMLButtonElement {
  const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.trim() === name || x.getAttribute("aria-label") === name);
  if (b === undefined) {
    throw new Error(`no button "${name}" in ${document.body.innerHTML}`);
  }
  return b;
}

beforeEach(() => {
  current = status();
  events = [event()];
  calls = [];
  mockIPC(backend);
});

afterEach(() => {
  if (card !== undefined) {
    unmount(card);
    card = undefined;
  }
  clearMocks();
  document.body.innerHTML = "";
});

describe("calendar helpers", () => {
  it("checks Rust's status", () => {
    expect(parseCalendarStatus(status())).toEqual(status());
    expect(() => parseCalendarStatus({ ...status(), enabled: "yes" })).toThrow();
    expect(() => parseCalendarStatus(null)).toThrow();
  });

  it("reads a local day as RFC 3339 with the offset", () => {
    const { timeMin, timeMax } = dayRange(new Date(2026, 11, 11, 15, 30));
    expect(timeMin).toMatch(/^2026-12-11T00:00:00[+-]\d{2}:\d{2}$/);
    expect(timeMax).toMatch(/^2026-12-12T00:00:00[+-]\d{2}:\d{2}$/);
    expect(addDays("2026-12-31", 1)).toBe("2027-01-01");
  });

  it("turns the form into a draft, all-day days inclusive in the form and exclusive for Google", () => {
    const form = formFor(event({ allDay: true, start: "2026-12-11", end: "2026-12-13" }), "c", "2026-12-11");
    expect([form.startDate, form.endDate]).toEqual(["2026-12-11", "2026-12-12"]);
    const draft = draftOf(form);
    expect(typeof draft === "object" && [draft.start, draft.end]).toEqual(["2026-12-11", "2026-12-13"]);
    expect(draftOf({ ...form, summary: " " })).toBe("Give the event a title.");
    expect(draftOf({ ...form, endDate: "2026-12-10" })).toBe("The last day cannot be before the first.");
    const timed = formFor(null, "c", "2026-12-11", new Date(2026, 11, 11, 10, 20));
    expect([timed.startTime, timed.endTime]).toEqual(["11:00", "12:00"]);
    expect(draftOf({ ...timed, summary: "x", endTime: "10:00" })).toBe("The event must end after it starts.");
  });
});

describe("the calendar card", () => {
  it("is hidden while the feature is off", async () => {
    current = status({ enabled: false });
    card = mount(CalendarCard, { target: document.body });
    await settle();
    expect(document.querySelector("#overview-calendar")).toBeNull();
  });

  it("says when this build cannot link", async () => {
    current = status({ configured: false });
    card = mount(CalendarCard, { target: document.body });
    await settle();
    expect(document.body.textContent).toContain("cannot be linked in this build");
    expect(() => button("Link Google Calendar")).toThrow();
  });

  it("links, shows the day and unlinks", async () => {
    card = mount(CalendarCard, { target: document.body });
    await settle();
    button("Link Google Calendar").click();
    await settle();
    expect(document.body.textContent).toContain("Stand-up");
    expect(document.body.textContent).toContain("Linked to me@example.com");
    const read = calls.find((c) => c.cmd === CALENDAR_EVENTS)?.payload as { timeMin: string; timeMax: string };
    expect(read.timeMin).toMatch(/T00:00:00[+-]/);
    button("Unlink").click();
    flushSync();
    expect(document.body.textContent).toContain("Unlink on every computer?");
    button("Unlink").click();
    await settle();
    expect(calls.some((c) => c.cmd === CALENDAR_UNLINK)).toBe(true);
    expect(button("Link Google Calendar")).toBeTruthy();
  });

  it("adds and deletes an event", async () => {
    current = status({ email: "me@example.com", linkedAtMs: 1 });
    card = mount(CalendarCard, { target: document.body });
    await settle();
    button("Add event").click();
    flushSync();
    const title = document.querySelector<HTMLInputElement>("#cal-summary");
    expect(title).not.toBeNull();
    title!.value = "Lunch";
    title!.dispatchEvent(new Event("input"));
    flushSync();
    button("Save").click();
    await settle();
    const save = calls.find((c) => c.cmd === CALENDAR_SAVE_EVENT)?.payload as { calendarId: string; eventId: unknown; draft: { summary: string } };
    expect(save.calendarId).toBe("me@example.com");
    expect(save.eventId).toBeNull();
    expect(save.draft.summary).toBe("Lunch");
    expect(document.body.textContent).toContain("Lunch");

    [...document.querySelectorAll<HTMLButtonElement>("button.event")].find((x) => x.textContent?.includes("Stand-up"))!.click();
    flushSync();
    expect(document.querySelector<HTMLInputElement>("#cal-summary")?.value).toBe("Stand-up");
    button("Delete").click();
    await settle();
    expect(calls.find((c) => c.cmd === CALENDAR_DELETE_EVENT)?.payload).toEqual({ calendarId: "me@example.com", eventId: "e1", etag: '"1"' });
    expect(document.body.textContent).not.toContain("Stand-up");
  });

  it("shows an event the user may not change read only", async () => {
    current = status({ email: "me@example.com", linkedAtMs: 1 });
    events = [event({ editable: false, summary: "Invite" })];
    card = mount(CalendarCard, { target: document.body });
    await settle();
    [...document.querySelectorAll<HTMLButtonElement>("button.event")][0]!.click();
    flushSync();
    expect(document.body.textContent).toContain("You cannot change this event here");
    expect(() => button("Delete")).toThrow();
  });

  it("asks to link again when Google no longer accepts the link", async () => {
    current = status({ email: "me@example.com", linkedAtMs: 1, needsRelink: true });
    card = mount(CalendarCard, { target: document.body });
    await settle();
    expect(document.body.textContent).toContain("Google no longer accepts the link");
    expect(button("Link again")).toBeTruthy();
  });
});
