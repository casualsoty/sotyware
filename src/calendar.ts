// Typed access to the calendar (ADR-064; src-tauri/src/calendar/). Rust
// links Google Calendar (the sign-in opens in the browser, tokens never reach
// the page), reads a day's events and adds, changes and deletes them; a change
// carries the event's etag, so one changed elsewhere meanwhile is refused.
// Responses are checked, so a Rust/TypeScript mismatch fails loudly. The
// date helpers turn the page's local dates and times into what Rust takes.
import { call } from "./cloud";
import { LOCALE } from "./format";

export const CALENDAR_STATUS = "calendar_status";
export const CALENDAR_LINK = "calendar_link";
export const CALENDAR_CANCEL_LINK = "calendar_cancel_link";
export const CALENDAR_UNLINK = "calendar_unlink";
export const CALENDAR_EVENTS = "calendar_events";
export const CALENDAR_SAVE_EVENT = "calendar_save_event";
export const CALENDAR_DELETE_EVENT = "calendar_delete_event";

/** `CalendarStatus` in src-tauri/src/calendar/mod.rs. */
export interface CalendarStatus {
  enabled: boolean;
  configured: boolean;
  email: string | null;
  linkedAtMs: number | null;
  linking: boolean;
  needsRelink: boolean;
  syncsFromMs: number;
  storageError: string | null;
}

/** `CalendarInfo` in src-tauri/src/calendar/model.rs. */
export interface CalendarInfo {
  id: string;
  name: string;
  color: string | null;
  writable: boolean;
  primary: boolean;
}

/** `Event` in src-tauri/src/calendar/model.rs. Timed: RFC 3339; all-day:
 * `YYYY-MM-DD`, `end` the day after the last one. */
export interface CalendarEvent {
  id: string;
  calendarId: string;
  etag: string;
  summary: string;
  location: string;
  description: string;
  allDay: boolean;
  start: string;
  end: string;
  htmlLink: string | null;
  recurring: boolean;
  editable: boolean;
}

/** `DayEvents` in src-tauri/src/calendar/mod.rs. */
export interface DayEvents {
  calendars: CalendarInfo[];
  events: CalendarEvent[];
  failed: string[];
}

/** `EventDraft` in src-tauri/src/calendar/model.rs. */
export interface EventDraft {
  summary: string;
  location: string;
  description: string;
  allDay: boolean;
  start: string;
  end: string;
  timeZone: string;
}

function invalid(what: string, value: unknown): Error {
  return new Error(`invalid ${what}: ${JSON.stringify(value)}`);
}

function record(what: string, value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw invalid(what, value);
  }
  return value as Record<string, unknown>;
}

function str(v: unknown): v is string {
  return typeof v === "string";
}

function strOrNull(v: unknown): v is string | null {
  return v === null || typeof v === "string";
}

function msOrNull(v: unknown): v is number | null {
  return v === null || (typeof v === "number" && Number.isSafeInteger(v));
}

export function parseCalendarStatus(value: unknown): CalendarStatus {
  const r = record("calendar status", value);
  const { enabled, configured, email, linkedAtMs, linking, needsRelink, syncsFromMs, storageError } = r;
  if (
    typeof enabled !== "boolean" ||
    typeof configured !== "boolean" ||
    !strOrNull(email) ||
    !msOrNull(linkedAtMs) ||
    typeof linking !== "boolean" ||
    typeof needsRelink !== "boolean" ||
    typeof syncsFromMs !== "number" ||
    !strOrNull(storageError)
  ) {
    throw invalid("calendar status", value);
  }
  return { enabled, configured, email, linkedAtMs, linking, needsRelink, syncsFromMs, storageError };
}

function parseCalendarInfo(value: unknown): CalendarInfo {
  const { id, name, color, writable, primary } = record("calendar", value);
  if (!str(id) || !str(name) || !strOrNull(color) || typeof writable !== "boolean" || typeof primary !== "boolean") {
    throw invalid("calendar", value);
  }
  return { id, name, color, writable, primary };
}

export function parseCalendarEvent(value: unknown): CalendarEvent {
  const r = record("event", value);
  const { id, calendarId, etag, summary, location, description, allDay, start, end, htmlLink, recurring, editable } = r;
  if (
    !str(id) ||
    !str(calendarId) ||
    !str(etag) ||
    !str(summary) ||
    !str(location) ||
    !str(description) ||
    typeof allDay !== "boolean" ||
    !str(start) ||
    !str(end) ||
    !strOrNull(htmlLink) ||
    typeof recurring !== "boolean" ||
    typeof editable !== "boolean"
  ) {
    throw invalid("event", value);
  }
  return { id, calendarId, etag, summary, location, description, allDay, start, end, htmlLink, recurring, editable };
}

export function parseDayEvents(value: unknown): DayEvents {
  const { calendars, events, failed } = record("day", value);
  if (!Array.isArray(calendars) || !Array.isArray(events) || !Array.isArray(failed) || !failed.every(str)) {
    throw invalid("day", value);
  }
  return { calendars: calendars.map(parseCalendarInfo), events: events.map(parseCalendarEvent), failed };
}

export async function calendarStatus(): Promise<CalendarStatus> {
  return parseCalendarStatus(await call(CALENDAR_STATUS));
}

/** Opens Google's sign-in in the browser; resolves once the browser came
 * back (or the sign-in was cancelled, refused or timed out: rejects). */
export async function linkCalendar(): Promise<CalendarStatus> {
  return parseCalendarStatus(await call(CALENDAR_LINK));
}

export async function cancelCalendarLink(): Promise<void> {
  await call(CALENDAR_CANCEL_LINK);
}

export async function unlinkCalendar(): Promise<CalendarStatus> {
  return parseCalendarStatus(await call(CALENDAR_UNLINK));
}

export async function dayEvents(timeMin: string, timeMax: string): Promise<DayEvents> {
  return parseDayEvents(await call(CALENDAR_EVENTS, { timeMin, timeMax }));
}

/** Adds (`event` null) or changes an event. */
export async function saveEvent(calendarId: string, event: CalendarEvent | null, draft: EventDraft): Promise<CalendarEvent> {
  return parseCalendarEvent(
    await call(CALENDAR_SAVE_EVENT, { calendarId, eventId: event?.id ?? null, etag: event?.etag ?? null, draft }),
  );
}

export async function deleteEvent(event: CalendarEvent): Promise<void> {
  await call(CALENDAR_DELETE_EVENT, { calendarId: event.calendarId, eventId: event.id, etag: event.etag });
}

// Dates and times. The page works in the computer's time zone; Rust and
// Google take RFC 3339 with an offset.

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

/** `YYYY-MM-DD` of `d` in local time. */
export function localDate(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** `HH:MM` of `d` in local time. */
export function localTime(d: Date): string {
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** `d` as RFC 3339 with its local offset (`2026-12-11T09:30:00+01:00`). */
export function rfc3339(d: Date): string {
  const off = -d.getTimezoneOffset();
  const sign = off >= 0 ? "+" : "-";
  const abs = Math.abs(off);
  return `${localDate(d)}T${localTime(d)}:${pad(d.getSeconds())}${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`;
}

/** Local midnight of `YYYY-MM-DD`. */
export function dateAt(date: string, time = "00:00"): Date {
  const [y, m, d] = date.split("-").map(Number);
  const [h, min] = time.split(":").map(Number);
  return new Date(y ?? 0, (m ?? 1) - 1, d ?? 1, h ?? 0, min ?? 0);
}

/** `YYYY-MM-DD` moved by `days`. */
export function addDays(date: string, days: number): string {
  const d = dateAt(date);
  d.setDate(d.getDate() + days);
  return localDate(d);
}

/** The local day containing `d`, as the range Rust reads. */
export function dayRange(d: Date): { timeMin: string; timeMax: string } {
  const start = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const end = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1);
  return { timeMin: rfc3339(start), timeMax: rfc3339(end) };
}

/** The computer's IANA time zone, or "" when the webview has none. */
export function timeZone(): string {
  try {
    return Intl.DateTimeFormat(LOCALE).resolvedOptions().timeZone ?? "";
  } catch {
    return "";
  }
}

/** The form the editor shows. All-day: `endDate` is the last day (inclusive). */
export interface EventForm {
  calendarId: string;
  summary: string;
  location: string;
  description: string;
  allDay: boolean;
  startDate: string;
  startTime: string;
  endDate: string;
  endTime: string;
}

/** The editor's form for `event`, or for a new one on `day` at the next
 * full hour (an hour long). */
export function formFor(event: CalendarEvent | null, calendarId: string, day: string, now: Date = new Date()): EventForm {
  if (event === null) {
    const start = localDate(now) === day ? new Date(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours() + 1) : dateAt(day, "09:00");
    const end = new Date(start.getTime() + 3_600_000);
    return {
      calendarId,
      summary: "",
      location: "",
      description: "",
      allDay: false,
      startDate: localDate(start),
      startTime: localTime(start),
      endDate: localDate(end),
      endTime: localTime(end),
    };
  }
  if (event.allDay) {
    return {
      calendarId: event.calendarId,
      summary: event.summary,
      location: event.location,
      description: event.description,
      allDay: true,
      startDate: event.start,
      startTime: "09:00",
      endDate: addDays(event.end, -1),
      endTime: "10:00",
    };
  }
  const start = new Date(event.start);
  const end = new Date(event.end);
  return {
    calendarId: event.calendarId,
    summary: event.summary,
    location: event.location,
    description: event.description,
    allDay: false,
    startDate: localDate(start),
    startTime: localTime(start),
    endDate: localDate(end),
    endTime: localTime(end),
  };
}

/** The draft Rust takes for `form`, or why it cannot be saved. */
export function draftOf(form: EventForm): EventDraft | string {
  if (form.summary.trim() === "") {
    return "Give the event a title.";
  }
  const dateOk = (s: string): boolean => /^\d{4}-\d{2}-\d{2}$/.test(s);
  const timeOk = (s: string): boolean => /^\d{2}:\d{2}$/.test(s);
  if (!dateOk(form.startDate) || !dateOk(form.endDate)) {
    return "Choose the days.";
  }
  const base = { summary: form.summary.trim(), location: form.location, description: form.description, timeZone: timeZone() };
  if (form.allDay) {
    if (form.endDate < form.startDate) {
      return "The last day cannot be before the first.";
    }
    return { ...base, allDay: true, start: form.startDate, end: addDays(form.endDate, 1) };
  }
  if (!timeOk(form.startTime) || !timeOk(form.endTime)) {
    return "Choose the times.";
  }
  const start = dateAt(form.startDate, form.startTime);
  const end = dateAt(form.endDate, form.endTime);
  if (end.getTime() <= start.getTime()) {
    return "The event must end after it starts.";
  }
  return { ...base, allDay: false, start: rfc3339(start), end: rfc3339(end) };
}
