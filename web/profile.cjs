// Optional timing for smoke.cjs. Observe only the local synthetic workload.
const assert = require("node:assert/strict");

function observe() {
    const samples = [];
    let pending;
    window.transferProfile = samples;
    // The page installs onmessage after creating each WebSocket. Retain
    // timings only, including across reconnects within this document.
    window.WebSocket = class extends WebSocket {
        set onmessage(handler) {
            super.onmessage = handler && function(event) {
                const start = performance.now();
                handler.call(this, event);
                const received = performance.now();
                if (window.expectedRow && event.data.includes('"page"') &&
                    event.data.includes(JSON.stringify(window.expectedRow))) {
                    window.expectedRow = undefined;
                    pending = {start, handler:received-start};
                }
            };
        }
        get onmessage() {return super.onmessage;}
    };
    for (const gl of [WebGLRenderingContext, WebGL2RenderingContext]) {
        const draw = gl.prototype.drawElements;
        gl.prototype.drawElements = function(...args) {
            const result = draw.apply(this, args);
            if (pending && this.canvas.id === "chat") {
                const sample = pending;
                pending = undefined;
                sample.draw = performance.now() - sample.start;
                requestAnimationFrame(() => {
                    sample.frame = performance.now() - sample.start;
                    samples.push(sample);
                });
            }
            return result;
        };
    }
}

async function measure(tab, send, visibility) {
    const heap = () => tab.evaluate(() => performance.memory?.usedJSHeapSize);
    const before = await heap();
    for (let i=0; i<33; i++) {
        const text = "profile-row-" + i;
        const count = await tab.evaluate(text => {
            window.expectedRow = text;
            return window.transferProfile.length;
        }, text);
        send(text);
        await tab.waitForFunction(n => window.transferProfile.length > n, count);
    }
    const rows = await tab.evaluate(() => window.transferProfile.slice(3));
    assert.equal(rows.length,30);
    const timing = {};
    for (const key of ["handler","draw","frame"]) {
        const values = rows.map(row=>row[key]).sort((a,b)=>a-b);
        timing[key] = {p50_ms:values[14],p95_ms:values[28]};
    }
    await visibility(true);
    for (let i=0;i<8;i++) send("profile-row-hidden-" + i);
    const count = await tab.evaluate(() => {
        window.expectedRow = "profile-row-hidden-7";
        return window.transferProfile.length;
    });
    const start = performance.now();
    await Promise.all([tab.waitForEvent("websocket"),visibility(false)]);
    await tab.waitForFunction(n => window.transferProfile.length > n, count);
    console.log(JSON.stringify({timing,heapBefore:before,heapAfter:await heap(),
        resume_ms:performance.now()-start}));
}

module.exports = {observe, measure};
