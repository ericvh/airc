// Exercise the release bundle and a disposable daemon in an isolated browser.
const {chromium} = require("playwright-core");
const {execFileSync,spawn} = require("node:child_process");
const {mkdtempSync,rmSync} = require("node:fs");
const {join} = require("node:path");
const {once} = require("node:events");
const {setTimeout:delay} = require("node:timers/promises");
const assert = require("node:assert/strict");
const {createServer} = require("node:net");

async function freePort() {
    const server = createServer().listen(0,"127.0.0.1");
    await once(server,"listening");
    const port = server.address().port;
    server.close();
    return String(port);
}

async function run() {
    const dir = mkdtempSync("/tmp/airc-web-");
    const airc = process.env.AIRC || "airc";
    const options = ["--state-dir",join(dir,"state"),"--json"];
    const cli = (...args) => JSON.parse(execFileSync(airc,[...options,...args],{stdio:"pipe"})).result;
    let daemon, proxy, browser;
    try {
        const port = await freePort();
        const https = await freePort();
        const origin = "https://localhost:" + https;
        const cert = join(dir,"cert.pem"), key = join(dir,"key.pem");
        execFileSync("openssl",["req","-x509","-newkey","rsa:2048","-nodes","-days","1",
            "-subj","/CN=localhost","-keyout",key,"-out",cert],{stdio:"ignore"});
        cli("init","--suite","classic");
        daemon = spawn(airc,[...options,"daemon","run","--no-relay","--loopback","--web-port",port,"--web-origin",origin]);
        for(let i=0;i<100;i++){
            try {cli("daemon","status");break;} catch {await delay(100);}
        }
        const group = cli("channel","create","browser").channel;
        const helper = cli("sub","create",group).identity;
        cli("message","send",group,"Earlier chat");
        const {token,id} = cli("web","issue",helper,"--origin",origin);
        cli("web","offer",group,"--origin",origin,"--allow-anonymous");
        proxy = spawn(process.execPath,[join(__dirname,"serve.mjs"),cert,key,https,port]);
        await once(proxy.stdout,"data");
        browser = await chromium.launch({executablePath:process.env.CHROME,headless:true,args:["--enable-unsafe-swiftshader"]});
        const context = await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:960,height:720}});
        context.setDefaultTimeout(12000);
        const profile = process.env.AIRC_WEB_PROFILE ? require("./profile.cjs") : null;
        if (profile) await context.addInitScript(profile.observe);
        let exposed = false, errors = 0;
        const inspect = value => {
            exposed ||= String(value).includes("web:v1.") || String(value).includes("epoch_key");
        };
        const admissions = new WeakMap();
        async function openTab() {
            const tab = await context.newPage();
            tab.on("pageerror",()=>{errors++;});
            tab.on("console",m=>inspect(m.text()));
            tab.on("websocket",ws=>{
                ws.on("framereceived",({payload})=>{
                    const status = JSON.parse(String(payload)).v1.status;
                    if (status?.guest && !admissions.has(tab)) admissions.set(tab,status);
                });
                for(const direction of ["framesent","framereceived"]) ws.on(direction,({payload})=>inspect(payload));
            });
            await tab.goto(origin);
            await tab.locator("#guests button").waitFor();
            return tab;
        }
        async function login(tab, key) {
            await tab.fill("#token",key);
            await tab.click("#signin");
            assert.equal(await tab.inputValue("#token"),"");
        }
        const writer = tab => tab.locator("#access").filter({hasText:"Writer"}).waitFor();
        const page = await openTab();
        await login(page,token);
        await writer(page);
        await delay(500);
        const canvas = await page.locator("#chat").boundingBox();
        await page.mouse.click(canvas.x+110,canvas.y+canvas.height-34);
        await page.keyboard.type("From the browser");
        await page.keyboard.press("Enter");
        let sent;
        for(let i=0;i<30 && !sent;i++){
            await delay(150);
            sent=cli("message","read",group,"--after","0").items.find(m=>m.text==="From the browser");
        }
        assert.ok(sent && sent.author===helper,"browser writer attribution");
        console.log("Writer proof, chat and attribution passed");
        const second = await openTab();
        await login(second,token);
        await writer(second);
        await page.click("#logout");
        await page.locator("#guests button").waitFor();
        // Headless Chromium keeps both tabs visible. Drive the visibility
        // events explicitly and require a real new connection on return.
        const visibility = hidden => second.evaluate(value=>{
            if (value) Object.defineProperty(document,"hidden",{value:true,configurable:true});
            else delete document.hidden;
            document.dispatchEvent(new Event("visibilitychange"));
        },hidden);
        if (profile) await profile.measure(second, text => cli("message","send",group,text), visibility);
        await visibility(true);
        assert.ok(await second.isHidden("#room"));
        assert.equal(await second.textContent("#access"),"");
        await Promise.all([second.waitForEvent("websocket"),visibility(false)]);
        await writer(second);
        const replacement = cli("web","issue",helper,"--origin",origin,"--replace",id);
        await second.locator("#signin").waitFor();
        assert.equal(await second.textContent("#access"),"");
        await login(second,token);
        await second.locator("#notice").filter({hasText:/Session (unavailable|ended)/}).waitFor();
        await login(second,replacement.token);
        await writer(second);
        cli("web","revoke",replacement.id);
        await second.locator("#signin").waitFor();
        console.log("Two tabs, sign-out, resume, replacement and revocation passed");
        await page.locator("#guests button").click();
        await page.locator("#access").filter({hasText:"Guest reader"}).waitFor();
        assert.ok(await page.isVisible("#copy"));
        // Keep the test token off the system clipboard.
        await page.evaluate(()=>{
            Object.defineProperty(navigator,"clipboard",{
                value:{writeText:async value=>{ window.testCopy=value; }},
            });
        });
        await page.click("#copy");
        const copied = await page.evaluate(()=>{
            const key = window.testCopy;
            delete window.testCopy;
            return key;
        });
        assert.ok(copied?.startsWith("web:v1.") && copied.length===71);
        await login(second,copied);
        await second.locator("#access").filter({hasText:"Guest reader"}).waitFor();
        const original = admissions.get(page);
        const resumed = admissions.get(second);
        assert.ok(original?.identity && Number.isSafeInteger(original.expires_ms));
        assert.equal(resumed.identity,original.identity);
        assert.equal(resumed.expires_ms,original.expires_ms);
        assert.equal(await page.getAttribute("#access","title"),await second.getAttribute("#access","title"));
        cli("web","withdraw",group);
        await page.locator("#signin").waitFor();
        await second.locator("#signin").waitFor();
        for(const tab of [page,second]) {
            assert.equal(tab.url(),origin+"/");
            assert.deepEqual(await tab.evaluate(async()=>[localStorage.length,sessionStorage.length,(await caches.keys()).length,(await indexedDB.databases()).length]),[0,0,0,0]);
        }
        assert.deepEqual(await context.cookies(),[]);
        assert.equal(exposed,false);
        assert.equal(errors,0);
        console.log("Guest re-entry, withdrawal, frame and storage checks passed");
    } finally {
        await browser?.close();
        proxy?.kill();
        if(daemon) {
            try {cli("daemon","stop");} catch {daemon.kill();}
            if (daemon.exitCode===null) await once(daemon,"exit");
        }
        rmSync(dir,{recursive:true,force:true});
    }
}
run().catch(e=>{console.error(e.name, e.message.split("\n")[0].replace(/web:v1\.\S+/g,"[private]"));process.exitCode=1;});
