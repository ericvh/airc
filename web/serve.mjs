// Local HTTPS rehearsal with a separate daemon WebSocket listener.
import {readFileSync} from "node:fs";
import {createServer} from "node:https";
import {connect} from "node:net";

const [cert,key,httpsPort = "8443",daemonPort = "9079"] = process.argv.slice(2);
const origin = "https://localhost:" + httpsPort;
const files = new Map([
    ["/",["index.html","text/html; charset=utf-8"]],
    ["/app.js",["app.js","text/javascript"]],
    ["/app.css",["app.css","text/css"]],
    ["/pkg/airc_browser.js",["pkg/airc_browser.js","text/javascript"]],
    ["/pkg/airc_browser_bg.wasm",["pkg/airc_browser_bg.wasm","application/wasm"]]
]);
const server = createServer({key:readFileSync(key),cert:readFileSync(cert)}, (req,res) => {
    const file = files.get(req.url);
    if (!file || req.method !== "GET") return res.writeHead(404).end();
    res.writeHead(200,{
        "Content-Type": file[1],
        "Cache-Control":"no-store",
        "Referrer-Policy":"no-referrer",
        "X-Content-Type-Options":"nosniff",
        "Content-Security-Policy":"default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self' wss://localhost:" + httpsPort + "; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    });
    res.end(readFileSync(new URL(file[0],import.meta.url)));
});
server.on("upgrade",(req,socket,head)=>{
    if (req.url !== "/airc/v1" || req.method !== "GET" || req.headers.origin !== origin ||
        req.headers.upgrade?.toLowerCase() !== "websocket" || req.headers["sec-websocket-version"] !== "13" ||
        !req.headers["sec-websocket-key"]) return socket.destroy();
    const upstream = connect(Number(daemonPort),"127.0.0.1");
    upstream.on("error",()=>socket.destroy());
    socket.on("error",()=>upstream.destroy());
    socket.on("close",()=>upstream.destroy());
    upstream.on("close",()=>socket.destroy());
    upstream.write(["GET /airc/v1 HTTP/1.1","Host: localhost","Connection: Upgrade","Upgrade: websocket",
        "Sec-WebSocket-Version: 13","Sec-WebSocket-Key: " + req.headers["sec-websocket-key"],
        "Origin: " + origin,"",""].join("\r\n"));
    upstream.write(head);
    socket.pipe(upstream).pipe(socket);
});
server.listen(Number(httpsPort),"127.0.0.1",()=>console.log(origin));
