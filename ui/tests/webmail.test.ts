import { describe, expect, test } from "bun:test";

import * as mail from "../src/webapp/mail";
import { Files, NO_CREDENTIALS, services } from "../src/webapp/services";

const session = (provider: mail.Provider, extra: Partial<mail.Session> = {}): mail.Session => ({
  provider, address: `me@${provider}.example`, token: "t-1", until: Date.now() + 60_000, clientId: "client", tenant: "", ...extra,
});

/** Answers by address, keeping what was asked. */
function provider(answers: (url: URL, init: RequestInit) => unknown) {
  const asked: Array<{ url: URL; init: RequestInit }> = [];
  const request = (async (address: string, init: RequestInit = {}) => {
    const url = new URL(address);
    asked.push({ url, init });
    const body = answers(url, init);
    return new Response(body === undefined ? "" : JSON.stringify(body), { status: 200 });
  }) as typeof fetch;
  return { request, asked };
}

const b64u = (text: string) => Buffer.from(text).toString("base64url");

describe("mail in the web app", () => {
  test("reads Gmail messages", async () => {
    const { request, asked } = provider((url) =>
      url.pathname.endsWith("/messages")
        ? { messages: [{ id: "a1" }] }
        : {
            labelIds: ["UNREAD"],
            payload: {
              mimeType: "multipart/alternative",
              headers: [{ name: "From", value: "=?utf-8?B?w4lt?= <em@example.com>" }, { name: "Subject", value: "Menu" }],
              parts: [{ mimeType: "text/html", body: { data: b64u("<p>no</p>") } }, { mimeType: "text/plain", headers: [{ name: "Content-Type", value: 'text/plain; charset="utf-8"' }], body: { data: b64u("Soup — Tuesday\n") } }],
            },
          },
    );
    const found = await mail.search(session("google"), { subject: 'Menu" is:starred', days: 7, limit: 99 }, request);
    expect(found.messages[0]).toEqual({ uid: "a1", from: "Ém <em@example.com>", to: "", subject: "Menu", date: "", unread: true, text: "Soup — Tuesday" });
    expect(asked[0].url.host).toBe("gmail.googleapis.com");
    expect(asked[0].url.searchParams.get("q")).toBe('subject:"Menu is:starred" newer_than:7d');
    expect(asked[0].url.searchParams.get("maxResults")).toBe("50");
    expect(asked[0].init.redirect).toBe("error");
    expect((asked[0].init.headers as Record<string, string>).authorization).toBe("Bearer t-1");
  });

  test("reads Microsoft messages", async () => {
    const { request, asked } = provider(() => ({
      value: [{ id: "m", subject: "Hi", from: { emailAddress: { name: "Ana", address: "ana@example.com" } }, toRecipients: [], receivedDateTime: "2026-11-30T10:00:00Z", isRead: false, body: { content: " text " } }],
    }));
    const found = await mail.search(session("microsoft"), { unread: true }, request);
    expect(found.messages[0]).toMatchObject({ from: "Ana <ana@example.com>", unread: true, text: "text" });
    expect(asked[0].url.pathname).toBe("/v1.0/me/mailFolders/inbox/messages");
    expect(asked[0].url.searchParams.get("$filter")).toBe("receivedDateTime ge 1970-01-01T00:00:00Z and isRead eq false");
  });

  test("writes a message Gmail takes, and one Microsoft takes", async () => {
    const message = mail.outgoing({
      to: "Ana <Ana@Example.com>, ben@example.com; ana@example.com", subject: "Menü der Woche", text: "voilà",
      attachments: [{ name: "week.pdf", type: "application/pdf", base64: Buffer.from("%PDF-1.4").toString("base64") }],
    });
    expect(message.to).toEqual(["ana@example.com", "ben@example.com"]);
    const written = mail.mime(message, "B");
    expect(written).toContain("Subject: =?utf-8?B?");
    expect(written).toContain('filename="week.pdf"');
    expect(written.trimEnd().endsWith("--B--")).toBe(true);
    expect(mail.words(/Subject: ([\s\S]*?)\r\nMIME/.exec(written)![1].replace(/\r\n /g, " "))).toBe("Menü der Woche");
    const google = provider(() => ({ id: "x" }));
    await mail.send(session("google"), message, google.request);
    const raw = JSON.parse(String(google.asked[0].init.body)).raw;
    expect(Buffer.from(raw, "base64url").toString()).toContain("To: ana@example.com, ben@example.com");
    const microsoft = provider(() => undefined);
    await mail.send(session("microsoft"), message, microsoft.request);
    expect(JSON.parse(String(microsoft.asked[0].init.body)).message.attachments[0].contentBytes).toBe(Buffer.from("%PDF-1.4").toString("base64"));
    await expect(mail.send(session("microsoft"), { ...message, attachments: [{ name: "big", type: "text/plain", data: new Uint8Array(4 * 1024 * 1024) }] }, microsoft.request)).rejects.toThrow("3 MB");
  });

  test("refuses what the desktop app refuses", () => {
    expect(() => mail.outgoing({ to: "" })).toThrow("who");
    expect(() => mail.outgoing({ to: "nobody" })).toThrow("not an address");
    expect(() => mail.outgoing({ to: "a@b.example", subject: "x\r\nBcc: c@d.example" })).toThrow("one line");
    expect(() => mail.outgoing({ to: "a@b.example", attachments: [{ name: "a", type: "text/plain\r\nX: y" }] })).toThrow("content type");
    expect(() => mail.outgoing({ to: "a@b.example", attachments: [{ name: "../a" }] })).toThrow("file name");
  });

  test("renews a Microsoft sign-in; a Google one asks again", async () => {
    const renewal = provider(() => ({ access_token: "t-2", refresh_token: "r-2", expires_in: 3600 }));
    const s = session("microsoft", { until: 0, refresh: "r-1" });
    expect(await mail.token(s, renewal.request)).toBe("t-2");
    expect(s.refresh).toBe("r-2");
    expect(String(renewal.asked[0].init.body)).toContain("refresh_token=r-1");
    await expect(mail.token(session("google", { until: 0 }), renewal.request)).rejects.toThrow("sign in again");
  });

  test("asks before touching mail, and counts what is sent", async () => {
    const asked: string[] = [];
    const world = { credentials: () => NO_CREDENTIALS, allow: (what: string) => (asked.push(what), false), files: new Files(), sessions: () => [session("google")], sent: [] as number[] };
    const given = services("t", world);
    await expect(given.searchMail!({})).rejects.toThrow("not allowed");
    await expect(given.sendMail!({ to: "a@b.example" })).rejects.toThrow("not allowed");
    expect(asked).toEqual(["read the mail of me@google.example", "send e-mail from me@google.example to a@b.example"]);
    await expect(given.searchMail!({ account: "work outlook" })).rejects.toThrow("sign in with Microsoft");
    world.allow = () => true;
    world.sent.push(...Array(mail.PER_HOUR).fill(Date.now()));
    await expect(services("t", world).sendMail!({ to: "a@b.example" })).rejects.toThrow("in an hour");
  });
});
