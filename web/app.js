import init, {Client} from "./pkg/airc_browser.js";

const byId = id => document.getElementById(id);
const input = byId("token");
const notice = byId("notice");
const room = byId("room");
const signin = byId("signin");
const copy = byId("copy");
let client, socket, session, suspended = false;
let busy = false;
const endpoint = "wss://" + location.host + "/airc/v1";

function closeSocket() {
    if (socket) {
        socket.onclose = socket.onmessage = socket.onopen = null;
        socket.close();
        socket = null;
    }
}

function clearView() {
    room.hidden = true;
    session = null;
    for (const id of ["access","group","expires"]) {
        byId(id).textContent = "";
        byId(id).title = "";
    }
    copy.textContent = "Copy guest token";
    copy.hidden = true;
}

function end(message) {
    clearView();
    client.logout();
    closeSocket();
    suspended = busy = false;
    input.value = "";
    byId("welcome").hidden = false;
    notice.textContent = message;
    discover();
}

function clock() {
    if (!session) return;
    const seconds = Math.ceil((session.expires_ms - Date.now()) / 1000);
    if (seconds <= 0) return end("Session ended.");
    const time = new Date(session.expires_ms).toISOString().slice(0,19).replace("T"," ");
    byId("expires").textContent = time + " UTC · " + Math.floor(seconds/60) + "m " + seconds%60 + "s left";
}

function show() {
    session = JSON.parse(client.status());
    const role = session.archived ? "Archive" : session.guest ? "Guest reader" : session.writer ? "Writer" : "Reader";
    byId("group").textContent = session.group.slice(0,16);
    byId("group").title = session.group;
    byId("access").textContent = role + " · " + session.identity.slice(0,13) + " · Issued by " + session.issuer.slice(0,13);
    byId("access").title = session.identity + " · " + session.issuer;
    copy.hidden = !session.guest;
    byId("welcome").hidden = true;
    room.hidden = false;
    clock();
}

function connect() {
    busy = true;
    notice.textContent = "Verifying access…";
    closeSocket();
    const ws = socket = new WebSocket(endpoint);
    ws.onopen = () => {
        try { client.connect(ws); } catch { end("Could not start a session."); }
    };
    ws.onclose = () => end("Session ended. Sign in again to reconnect.");
    ws.onmessage = event => {
        try {
            if (client.receive(event.data)) show();
            else if (session) clearView();
        } catch { end("Session unavailable."); }
    };
}

function discover() {
    const guests = byId("guests");
    guests.replaceChildren();
    const ws = socket = new WebSocket(endpoint);
    ws.onmessage = event => {
        const offers = JSON.parse(event.data).v1.offers;
        closeSocket();
        for (const offer of offers) {
            const button = document.createElement("button");
            button.className = "secondary";
            button.textContent = "Continue as guest · " + offer.group.slice(0,16);
            button.title = offer.group;
            button.onclick = () => {
                if (busy) return;
                input.value = "";
                client.guest(JSON.stringify(offer));
                connect();
            };
            guests.append(button);
        }
    };
    ws.onclose = () => {notice.textContent = "Cannot reach the host. Reload to retry.";};
}

try {
    if (location.protocol !== "https:") throw new Error();
    await init();
    client = new Client();
    await client.start(byId("chat"));
    input.disabled = signin.disabled = false;
    notice.textContent = "";
    discover();
    signin.onclick = () => {
        if (busy) return;
        const valid = client.import(input.value);
        input.value = "";
        if (valid) connect();
        else notice.textContent = "Enter a valid web:v1 token.";
    };
    input.onkeydown = event => {if (event.key === "Enter") signin.click();};
    byId("logout").onclick = () => end("Signed out.");
    copy.onclick = async () => {
        try {
            await navigator.clipboard.writeText(client.copy_guest());
            copy.textContent = "Copied";
        } catch { copy.textContent = "Copy failed"; }
    };
    setInterval(clock,1000);
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) {
            input.value = "";
            if (session) {
                suspended = true;
                clearView();
                client.suspend();
                closeSocket();
            } else if (busy && !suspended) end("Sign in again.");
        } else if (suspended) {
            suspended = false;
            connect();
        }
    });
    window.addEventListener("pagehide", () => {
        input.value = "";
        clearView();
        client.logout();
        closeSocket();
    });
    window.addEventListener("pageshow", e => {if (e.persisted) location.reload();});
} catch {
    notice.textContent = "AiRC needs HTTPS, WebAssembly and WebGL. Check your browser and reload.";
}
