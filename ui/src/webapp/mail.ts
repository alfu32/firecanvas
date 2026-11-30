/**
 * Mail of the visitor's Google or Microsoft account in an exported web app
 * (D-053), signed in with the visitor's own app registration. Tokens are held
 * in memory only: they are gone when the page is closed or reloaded.
 */

export type Provider = "google" | "microsoft";

export interface Session {
  provider: Provider;
  address: string;
  token: string;
  /** When the access token stops working. */
  until: number;
  refresh?: string;
  clientId: string;
  tenant: string;
}

const MAX_MESSAGES = 50;
const MAX_TEXT = 4000;
const MAX_RECIPIENTS = 10;
const MAX_BODY = 500 * 1024;
const MAX_ATTACHED = 10 * 1024 * 1024;
const MAX_GRAPH_ATTACHED = 3 * 1024 * 1024;
export const PER_HOUR = 20;

const GOOGLE_SCOPES = "https://www.googleapis.com/auth/gmail.readonly https://www.googleapis.com/auth/gmail.send";
const MICROSOFT_SCOPES = "offline_access User.Read Mail.Read Mail.Send";
const GMAIL = "https://gmail.googleapis.com/gmail/v1/users/me";
const GRAPH = "https://graph.microsoft.com/v1.0/me";

type Fetch = typeof fetch;

// ---------------------------------------------------------------- sign-in

const encoder = new TextEncoder();
export const base64 = (bytes: Uint8Array) => {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
};
const base64url = (bytes: Uint8Array) => base64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
export const fromBase64 = (text: string) =>
  Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/").replace(/\s+/g, "")), (c) => c.charCodeAt(0));

async function call(request: Fetch, url: string, token: string, init: RequestInit = {}): Promise<any> {
  // the token goes to the provider only: redirects are not followed
  const response = await request(url, {
    ...init,
    redirect: "error",
    headers: { authorization: `Bearer ${token}`, prefer: 'outlook.body-content-type="text"', ...(init.headers as Record<string, string>) },
  });
  const text = await response.text();
  let body: any = null;
  try {
    body = JSON.parse(text);
  } catch {
    /* an empty answer */
  }
  if (!response.ok) throw new Error(`the provider answered ${response.status}: ${String(body?.error?.message ?? "no details").slice(0, 300)}`);
  return body;
}

/** Marks the answer of a sign-in that this kind of page started. */
export const STATE_MARK = "fc-signin.";
const CHANNEL = "firecanvas:signin";

/**
 * In the window a provider sent back: hand the answer to the page that waits
 * and say so. False when this is an ordinary visit.
 */
export function answerSignIn(): boolean {
  const query = new URLSearchParams(location.search);
  if (!query.get("state")?.startsWith(STATE_MARK)) return false;
  const channel = new BroadcastChannel(CHANNEL);
  channel.postMessage(location.search);
  channel.close();
  history.replaceState(null, "", location.pathname);
  document.body.textContent = "Signed in or refused: return to the app. This window can be closed.";
  setTimeout(() => window.close(), 300);
  return true;
}

export const redirectAddress = () => location.origin + location.pathname;

/** Whether the page was opened from a web address that providers accept. */
export function canSignIn(): string {
  if (location.protocol === "https:" || (location.protocol === "http:" && ["localhost", "127.0.0.1"].includes(location.hostname))) return "";
  return "Signing in works only when this app is opened from a web address (https, or http://localhost), not as a file.";
}

async function microsoftTokens(request: Fetch, tenant: string, fields: Record<string, string>) {
  const response = await request(`https://login.microsoftonline.com/${encodeURIComponent(tenant || "common")}/oauth2/v2.0/token`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams(fields).toString(),
    redirect: "error",
  });
  const body = await response.json().catch(() => ({}));
  if (!response.ok || typeof body.access_token !== "string") {
    if (body.error === "invalid_grant") throw new Error("permission required: the sign-in has expired, sign in again under Accounts");
    throw new Error(`the provider answered ${response.status} ${body.error ?? ""} ${String(body.error_description ?? "").slice(0, 300)}`);
  }
  return body as { access_token: string; refresh_token?: string; expires_in?: number };
}

/** Microsoft: the code flow with PKCE in a window of its own. */
export async function signInMicrosoft(clientId: string, tenant: string, popup: Window): Promise<Session> {
  const random = () => base64url(crypto.getRandomValues(new Uint8Array(32)));
  const state = STATE_MARK + random();
  const verifier = random();
  const challenge = base64url(new Uint8Array(await crypto.subtle.digest("SHA-256", encoder.encode(verifier))));
  const redirect = redirectAddress();
  const channel = new BroadcastChannel(CHANNEL);
  const code = new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("the sign-in did not come back within five minutes")), 300_000);
    channel.onmessage = (event) => {
      const answer = new URLSearchParams(String(event.data));
      if (answer.get("state") !== state) return;
      clearTimeout(timer);
      const found = answer.get("code");
      if (found) resolve(found);
      else reject(new Error(`the provider refused the sign-in: ${answer.get("error_description") ?? answer.get("error") ?? "no reason given"}`));
    };
  });
  popup.location.href = `https://login.microsoftonline.com/${encodeURIComponent(tenant || "common")}/oauth2/v2.0/authorize?${new URLSearchParams({
    client_id: clientId,
    response_type: "code",
    redirect_uri: redirect,
    scope: MICROSOFT_SCOPES,
    state,
    code_challenge: challenge,
    code_challenge_method: "S256",
    prompt: "select_account",
  })}`;
  try {
    const tokens = await microsoftTokens(fetch.bind(globalThis), tenant, {
      client_id: clientId,
      grant_type: "authorization_code",
      code: await code,
      redirect_uri: redirect,
      code_verifier: verifier,
    });
    const me = await call(fetch.bind(globalThis), GRAPH, tokens.access_token);
    return {
      provider: "microsoft",
      address: me.mail ?? me.userPrincipalName ?? "your account",
      token: tokens.access_token,
      until: Date.now() + (tokens.expires_in ?? 300) * 1000 - 60_000,
      refresh: tokens.refresh_token,
      clientId,
      tenant,
    };
  } finally {
    channel.close();
    popup.close();
  }
}

const GOOGLE_SCRIPT = "https://accounts.google.com/gsi/client";

/** Google's own sign-in code, loaded when it is first needed. */
export function loadGoogle(): Promise<void> {
  if ((window as any).google?.accounts?.oauth2) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = GOOGLE_SCRIPT;
    script.onload = () => resolve();
    script.onerror = () => {
      script.remove();
      reject(new Error("Google's sign-in could not be loaded"));
    };
    document.head.append(script);
  });
}

/** Google: its token model. Call from a click, after `loadGoogle`. */
export function signInGoogle(clientId: string): Promise<Session> {
  const oauth = (window as any).google.accounts.oauth2;
  return new Promise((resolve, reject) => {
    const client = oauth.initTokenClient({
      client_id: clientId,
      scope: GOOGLE_SCOPES,
      callback: (answer: any) => {
        if (!answer.access_token) return reject(new Error(`the provider refused the sign-in: ${answer.error_description ?? answer.error ?? "no reason given"}`));
        call(fetch.bind(globalThis), `${GMAIL}/profile`, answer.access_token).then(
          (me) =>
            resolve({
              provider: "google",
              address: me.emailAddress ?? "your account",
              token: answer.access_token,
              until: Date.now() + Number(answer.expires_in ?? 300) * 1000 - 60_000,
              clientId,
              tenant: "",
            }),
          reject,
        );
      },
      error_callback: (e: any) => reject(new Error(`the sign-in window closed: ${e?.type ?? "unknown"}`)),
    });
    client.requestAccessToken();
  });
}

/** A token that still works, renewed when the provider allows it. */
export async function token(session: Session, request: Fetch): Promise<string> {
  if (Date.now() < session.until) return session.token;
  if (session.provider !== "microsoft" || !session.refresh) throw new Error("permission required: the sign-in has expired, sign in again under Accounts");
  const tokens = await microsoftTokens(request, session.tenant, { client_id: session.clientId, grant_type: "refresh_token", refresh_token: session.refresh });
  session.token = tokens.access_token;
  session.refresh = tokens.refresh_token ?? session.refresh;
  session.until = Date.now() + (tokens.expires_in ?? 300) * 1000 - 60_000;
  return session.token;
}

/** The session an object means by its account's name. */
export function pickSession(sessions: Session[], account: string): Session {
  const name = account.toLowerCase();
  const kind: Provider | null = /outlook|microsoft|exchange|office|hotmail/.test(name) ? "microsoft" : /google|gmail/.test(name) ? "google" : null;
  const found = kind ? sessions.find((s) => s.provider === kind) : sessions[0];
  if (!found) {
    const wanted = kind === "microsoft" ? "Microsoft" : kind === "google" ? "Google" : "Google or Microsoft";
    throw new Error(`permission required: sign in with ${wanted} under Accounts`);
  }
  return found;
}

// ---------------------------------------------------------------- reading

export interface Message {
  uid: string;
  from: string;
  to: string;
  subject: string;
  date: string;
  unread: boolean;
  text: string;
}

const plain = (term: unknown) => String(term ?? "").replace(/["\\\r\n]/g, "").trim();

const wanted = (filter: Record<string, unknown>) => Math.min(MAX_MESSAGES, Math.max(0, Math.round(Number(filter.limit) || 0)) || 10);

/** Encoded words in a header (RFC 2047). */
export function words(header: string): string {
  return header
    .replace(/(\?=)\s+(=\?)/g, "$1$2")
    .replace(/=\?([^?]+)\?([bq])\?([^?]*)\?=/gi, (whole, charset: string, kind: string, data: string) => {
      try {
        const bytes =
          kind.toLowerCase() === "b"
            ? fromBase64(data)
            : Uint8Array.from(data.replace(/_/g, " ").replace(/=([0-9a-f]{2})/gi, (_, h) => String.fromCharCode(parseInt(h, 16))), (c) => c.charCodeAt(0));
        return new TextDecoder(charset).decode(bytes);
      } catch {
        return whole;
      }
    });
}

const header = (part: any, name: string): string => part?.headers?.find((h: any) => h.name.toLowerCase() === name)?.value ?? "";

function partText(part: any, type: string): string | null {
  if (part?.mimeType === type && !part.filename && part.body?.data) {
    const charset = /charset="?([^";\s]+)/i.exec(header(part, "content-type"))?.[1] ?? "utf-8";
    const bytes = fromBase64(part.body.data);
    try {
      return new TextDecoder(charset).decode(bytes);
    } catch {
      return new TextDecoder().decode(bytes);
    }
  }
  for (const inner of part?.parts ?? []) {
    const found = partText(inner, type);
    if (found !== null) return found;
  }
  return null;
}

const stripped = (html: string) =>
  html
    .replace(/<(style|script|head)[\s\S]*?<\/\1>/gi, " ")
    .replace(/<(br|\/p|\/div|\/tr|\/li|\/h\d)[^>]*>/gi, "\n")
    .replace(/<[^>]*>/g, " ")
    .replace(/&nbsp;/g, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/[ \t]+/g, " ")
    .replace(/\s*\n\s*/g, "\n");

async function gmail(request: Fetch, auth: string, filter: Record<string, unknown>): Promise<Message[]> {
  let folder = plain(filter.folder);
  if (!folder || folder.toLowerCase() === "inbox") folder = "INBOX";
  const terms: string[] = [];
  for (const [operator, value] of [["from:", filter.from], ["subject:", filter.subject], ["", filter.contains]] as const) {
    if (plain(value)) terms.push(`${operator}"${plain(value)}"`);
  }
  if (filter.unread) terms.push("is:unread");
  if (Number(filter.days) > 0) terms.push(`newer_than:${Math.round(Number(filter.days))}d`);
  if (folder !== "INBOX") terms.unshift(`label:"${folder}"`);
  const query = new URLSearchParams({ maxResults: String(wanted(filter)) });
  if (folder === "INBOX") query.set("labelIds", folder);
  if (terms.length) query.set("q", terms.join(" "));
  const found = await call(request, `${GMAIL}/messages?${query}`, auth);
  const out: Message[] = [];
  for (const { id } of found?.messages ?? []) {
    const m = await call(request, `${GMAIL}/messages/${encodeURIComponent(id)}?format=full`, auth);
    const text = partText(m.payload, "text/plain") ?? stripped(partText(m.payload, "text/html") ?? "");
    out.push({
      uid: id,
      from: words(header(m.payload, "from")),
      to: words(header(m.payload, "to")),
      subject: words(header(m.payload, "subject")),
      date: header(m.payload, "date"),
      unread: !!m.labelIds?.includes("UNREAD"),
      text: text.trim().slice(0, MAX_TEXT),
    });
  }
  return out;
}

async function graph(request: Fetch, auth: string, filter: Record<string, unknown>): Promise<Message[]> {
  const folder = (plain(filter.folder) || "inbox").toLowerCase().replace(/ /g, "");
  const terms = ([["from:", filter.from], ["subject:", filter.subject], ["", filter.contains]] as const)
    .filter(([, v]) => plain(v))
    .map(([p, v]) => `"${p}${plain(v)}"`);
  const days = Math.round(Number(filter.days) || 0);
  const since = days > 0 ? new Date(Date.now() - days * 86_400_000).toISOString().slice(0, 10) : null;
  const query = new URLSearchParams({
    $top: String(terms.length ? MAX_MESSAGES : wanted(filter)),
    $select: "id,subject,from,toRecipients,receivedDateTime,isRead,body",
  });
  // a search cannot be combined with a filter: the rest is checked here
  if (terms.length) query.set("$search", terms.join(" AND "));
  else {
    query.set("$filter", `receivedDateTime ge ${since ?? "1970-01-01"}T00:00:00Z${filter.unread ? " and isRead eq false" : ""}`);
    query.set("$orderby", "receivedDateTime desc");
  }
  const found = await call(request, `${GRAPH}/mailFolders/${encodeURIComponent(folder)}/messages?${query}`, auth);
  const person = (v: any) => {
    const { name = "", address = "" } = v?.emailAddress ?? {};
    return !name || name === address ? address : `${name} <${address}>`;
  };
  return (found?.value ?? [])
    .filter((m: any) => (!filter.unread || m.isRead === false) && (!since || String(m.receivedDateTime) >= since))
    .slice(0, wanted(filter))
    .map((m: any) => ({
      uid: m.id,
      from: person(m.from),
      to: (m.toRecipients ?? []).map(person).join(", "),
      subject: m.subject ?? "",
      date: m.receivedDateTime,
      unread: m.isRead === false,
      text: String(m.body?.content ?? "").trim().slice(0, MAX_TEXT),
    }));
}

export async function search(session: Session, filter: Record<string, unknown>, request: Fetch): Promise<{ messages: Message[] }> {
  const auth = await token(session, request);
  return { messages: await (session.provider === "microsoft" ? graph : gmail)(request, auth, filter) };
}

// ---------------------------------------------------------------- sending

export interface Outgoing {
  to: string[];
  subject: string;
  text: string;
  attachments: Array<{ name: string; type: string; data: Uint8Array }>;
}

const ADDRESS = /^[^\s@<>,;"]+@[^\s@<>,;"]+$/;

/** A script's message, held to the desktop app's limits. */
export function outgoing(request: Record<string, unknown>): Outgoing {
  const listed = Array.isArray(request.to) ? request.to.map(String) : String(request.to ?? "").split(/[,;]/);
  const to = [
    ...new Set(
      listed
        .map((s) => s.trim())
        .filter(Boolean)
        .map((s) => {
          const address = (/<([^<>]*)>\s*$/.exec(s)?.[1] ?? s).trim().toLowerCase();
          if (!ADDRESS.test(address)) throw new Error(`'${s}' is not an address`);
          return address;
        }),
    ),
  ].sort();
  if (!to.length) throw new Error("say who the message goes to");
  if (to.length > MAX_RECIPIENTS) throw new Error(`a message goes to at most ${MAX_RECIPIENTS} addresses`);
  const subject = String(request.subject ?? "");
  if (subject.length > 200 || /[\r\n]/.test(subject)) throw new Error("the subject is one line of at most 200 characters");
  const text = String(request.text ?? "");
  if (encoder.encode(text).length > MAX_BODY) throw new Error("the message is longer than 500 KB");
  const attachments = ((request.attachments ?? []) as Array<Record<string, unknown>>).map((a) => {
    const name = String(a.name ?? "");
    if (!name || /[/\\\r\n"]/.test(name)) throw new Error("an attachment needs a plain file name");
    const type = String(a.type || "text/plain; charset=utf-8");
    if (!/^[\w.+-]+\/[\w.+-]+(\s*;\s*[\w-]+=[\w.-]+)*$/.test(type)) throw new Error(`'${type}' is not a content type`);
    return { name, type, data: a.base64 ? fromBase64(String(a.base64)) : encoder.encode(String(a.content ?? "")) };
  });
  if (attachments.length > 5 || attachments.reduce((n, a) => n + a.data.length, 0) > MAX_ATTACHED)
    throw new Error("at most five attachments of 10 MB together");
  return { to, subject, text, attachments };
}

const lines = (text: string) => text.replace(/.{76}/g, "$&\r\n");

/** A header value, as encoded words when it is not plain ASCII. */
function encoded(value: string): string {
  if (/^[\x20-\x7e]*$/.test(value)) return value;
  // whole characters, short enough for one word each
  const chunks = value.match(/[\s\S]{1,15}/gu) ?? [];
  return chunks.map((c) => `=?utf-8?B?${base64(encoder.encode(c))}?=`).join("\r\n ");
}

/** The message as MIME, which Gmail takes; Gmail adds the sender. */
export function mime(message: Outgoing, boundary = `fc-${crypto.randomUUID()}`): string {
  const head = [`To: ${message.to.join(", ")}`, `Subject: ${encoded(message.subject)}`, "MIME-Version: 1.0"];
  const body = ["Content-Type: text/plain; charset=utf-8", "Content-Transfer-Encoding: base64", "", lines(base64(encoder.encode(message.text)))];
  if (!message.attachments.length) return [...head, ...body].join("\r\n");
  const parts = [
    body,
    ...message.attachments.map((a) => [
      `Content-Type: ${a.type}`,
      `Content-Disposition: attachment; filename="${/^[\x20-\x7e]*$/.test(a.name) ? a.name : encoded(a.name)}"`,
      "Content-Transfer-Encoding: base64",
      "",
      lines(base64(a.data)),
    ]),
  ];
  return [
    ...head,
    `Content-Type: multipart/mixed; boundary="${boundary}"`,
    "",
    ...parts.flatMap((p) => [`--${boundary}`, ...p]),
    `--${boundary}--`,
    "",
  ].join("\r\n");
}

export async function send(session: Session, message: Outgoing, request: Fetch): Promise<{ to: string[] }> {
  const auth = await token(session, request);
  const post = (url: string, body: unknown) =>
    call(request, url, auth, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  if (session.provider === "microsoft") {
    if (message.attachments.reduce((n, a) => n + a.data.length, 0) > MAX_GRAPH_ATTACHED)
      throw new Error("Microsoft accepts at most 3 MB of attachments this way");
    await post(`${GRAPH}/sendMail`, {
      message: {
        subject: message.subject,
        body: { contentType: "Text", content: message.text },
        toRecipients: message.to.map((address) => ({ emailAddress: { address } })),
        attachments: message.attachments.map((a) => ({
          "@odata.type": "#microsoft.graph.fileAttachment",
          name: a.name,
          contentType: a.type,
          contentBytes: base64(a.data),
        })),
      },
    });
  } else {
    await post(`${GMAIL}/messages/send`, { raw: base64url(encoder.encode(mime(message))) });
  }
  return { to: message.to };
}
