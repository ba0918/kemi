// 保留して復元した会話（エージェントが parts で書いた返信と発言）と説明の見方を、実バイナリと実フォントで読む。
//
//   node scripts/test-explanation-view.mjs <kemi-bin>                     全部の節
//   node scripts/test-explanation-view.mjs <kemi-bin> --parts-only        復元した会話の parts（Markdown・コード・図・描けない表示）だけ
//   node scripts/test-explanation-view.mjs <kemi-bin> --navigation        説明の見方（目次・幅・版の更新・2 つの画面・保留と復元・参照）だけ
//   node scripts/test-explanation-view.mjs <kemi-bin> --live-navigation   --live の説明（ページの参照・保留と復元・渡す）だけ
//   node scripts/test-explanation-view.mjs <kemi-bin> --range-navigation  コミット範囲のグループ単位の参照だけ
//   node scripts/test-explanation-view.mjs <kemi-bin> --code-links        抜粋と保存した行（Outdated・Open in Code・畳み・引用・復元・--live）だけ
//   node scripts/test-explanation-view.mjs <kemi-bin> --code-panel        図の要素の印と、要素から開くコードの面だけ
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdir, readFile, writeFile, readdir, unlink } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { promisify } from 'node:util';
import { createServer } from 'node:http';

import { browserSession } from './lib/browser.mjs';
import { temporaryDirectory } from './lib/fixture.mjs';
import { getJson, isolatedEnvironment, kemiOutput, launchKemi, postJson, stopKemi } from './lib/kemi.mjs';

const run = promisify(execFile);
const sectionFlags = ['--parts-only', '--navigation', '--live-navigation', '--range-navigation', '--code-links', '--code-panel'];
const chosenSections = sectionFlags.filter(flag => process.argv.includes(flag));
/** 節を走らせるか。節を選ぶ引数が無ければ全部の節を走らせる。 */
const runs = flag => chosenSections.length === 0 || chosenSections.includes(flag);
const binary = resolve(process.argv[2]);
let root = await temporaryDirectory('kemi-parts-');
/** kemi の状態（セッションと結果）の置き場所。レビューするリポジトリの外に置き、節ごとに作り直す。 */
let state = await temporaryDirectory('kemi-parts-state-');
const session = `kemi-parts-${process.pid}`;
const { browser, evaluate: evaluateCode, waitFor: wait, close } = browserSession(session);
const evaluate = async code => {
  if (code.includes('await import')) {
    code=`(async()=>{${/;\s*true\s*$/.test(code) ? code.replace(/;\s*true\s*$/, ';return true;') : `return (${code});`}})()`;
  }
  return evaluateCode(code);
};
const frames = () => evaluate(`new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))`);
/** 文字のノード（式の文字列）の [start, end) を選ぶ。 */
async function selectText(node, start, end) {
  await evaluate(`(()=>{const n=${node};n.parentElement.scrollIntoView({block:'center'});const r=document.createRange();r.setStart(n,${start});r.setEnd(n,${end});const s=getSelection();s.removeAllRanges();s.addRange(r)})()`);
  await frames();
}
function start(args) {
  return launchKemi(binary, { cwd: root, state, args });
}
const bodyA = '**A begins**\n\n![external](https://example.invalid/a.png) ![relative](a.png) ![data](data:image/png;base64,AA) ![reference][r]\n\n[r]: https://example.invalid/ref.png\n\n<img src="html.png">\n\nA ends\n';
const codeB = { type: 'code', body: '<script>literal B</script>\n', language: 'pseudocode', role: 'example', title: 'Code B' };
const parts = [{ type: 'text', body: bodyA }, codeB, { type: 'text', body: '**C survives**' }];
// 描けないときの表示は、まだ描いていない本文で起こす（同じ本文を描き直させることに頼らない）。
const lateA = bodyA.replace('A ends', 'A ends late');
const lateReplyA = bodyA.replace('A ends', 'A ends in the reply');
/** 本文 body の text パーツが描けず、元の文のまま失敗の知らせと並んでいる所（無ければ undefined）を読む式。 */
const failedPart = body => `Array.from(document.querySelectorAll('pre')).find(e=>e.textContent===${JSON.stringify(body)} && e.previousElementSibling?.getAttribute('role')==='status' && e.previousElementSibling.textContent.includes('Network connection lost'))`;
/** text パーツの本文が bodies のどれかなら、描く頼みを通信の失敗にする（前に包んだものは外してから包む）。 */
const failRendering = bodies => `window.unwrappedFetch??=window.fetch; window.fetch=(input,init)=> { let part; try {part=JSON.parse(init?.body)} catch {} if(part?.type==='text' && ${JSON.stringify(bodies)}.includes(part.body)) return Promise.reject(new TypeError('Network connection lost')); return unwrappedFetch(input,init); }; true`;
/** 通信の失敗を外し、それから描く頼み（POST api/parts）の text パーツの本文を、頼んだ順に window.renderRequests に控える。 */
const countRendering = `window.unwrappedFetch??=window.fetch; window.renderRequests=[]; window.fetch=(input,init)=> { let part; try {part=JSON.parse(init?.body)} catch {} if(String(input).includes('api/parts') && part?.type==='text') renderRequests.push(part.body); return unwrappedFetch(input,init); }; true`;
const sequence = { type: 'sequence', title: 'Sequence operations', role: 'example', participants: [{ id: 'a', label: 'Reader' }, { id: 'b', label: 'Server' }], events: [{ type: 'message', from: 'a', to: 'b', label: 'Request', kind: 'call' }, { type: 'message', from: 'b', to: 'a', label: 'Response', kind: 'return' }, { type: 'message', from: 'a', to: 'a', label: 'Self', kind: 'call' }] };
const grid = { type: 'diagram', title: 'Grid example', role: 'example', source: `a = ${'長いラベル'.repeat(30)}\nb = ? Pending\n| a | b |\na -> b : next` };
const flow = { type: 'flow', title: 'Flow operations', role: 'proposal', nodes: [{id:'a',kind:'process',label:'First'},{id:'b',kind:'process',label:'Second'}], edges:[{from:'a',to:'b'}] };
const outside = { ...flow, title:'Outside canvas', canvas:{width:64,height:64} };
const collision = { ...flow, title:'Label collision', edges:[{from:'a',to:'b',label:{text:'one',position:{x:300,y:180}}},{from:'a',to:'b',label:{text:'two',position:{x:300,y:180}}}] };
const intrusion = { ...flow, title:'Route intrusion', nodes:[...flow.nodes,{id:'c',kind:'process',label:'Middle',position:{x:160,y:180}}], edges:[{from:'a',to:'b',via:[]}] };
const framed = {...sequence,title:'Alt and loop',events:[{type:'alt',branches:[{condition:'yes',messages:[sequence.events[0]]},{condition:'no',messages:[sequence.events[1]]}]},{type:'loop',condition:'repeat',messages:[sequence.events[0]]}]};
const selfLabel = '指されたファイルを読んで行を切り出す';
const selfCall = {...sequence,title:'Self call label',events:[{type:'message',from:'a',to:'a',label:selfLabel,kind:'call'},{type:'loop',condition:'Again',messages:[{type:'message',from:'b',to:'b',label:selfLabel,kind:'call'}]}]};
const decision = {type:'flow',title:'Decision and return',role:'confirmed',nodes:[{id:'a',kind:'start',label:'Begin',position:{x:160,y:100}},{id:'b',kind:'decision',label:'Ready?',position:{x:160,y:300}},{id:'c',kind:'end',label:'End',position:{x:160,y:520}}],edges:[{from:'a',to:'b'},{from:'b',to:'c',label:{text:'yes'}},{from:'b',to:'a',from_port:'east',to_port:'east',via:[{x:400,y:300},{x:400,y:100}],label:{text:'retry',position:{x:440,y:200}}}]};
const longEnd = {type:'flow',title:'Long end label',role:'example',nodes:[{id:'a',kind:'start',label:'Begin',position:{x:160,y:100}},{id:'b',kind:'end',label:'終わりのラベル'.repeat(6),position:{x:160,y:400}}],edges:[{from:'a',to:'b'}]};
const tallStart = {type:'flow',title:'Tall font start',role:'example',nodes:[{id:'a',kind:'start',label:'n'.repeat(40)}],edges:[]};
const touching = {type:'flow',title:'Allowed contact and crossing',role:'example',nodes:[{id:'a',kind:'process',label:'A',position:{x:160,y:100},width:180,height:64},{id:'b',kind:'process',label:'B',position:{x:340,y:100},width:180,height:64},{id:'c',kind:'process',label:'C',position:{x:160,y:400}},{id:'d',kind:'process',label:'D',position:{x:500,y:400}}],edges:[{from:'a',to:'d',from_port:'south',to_port:'north',via:[]},{from:'b',to:'c',from_port:'south',to_port:'north',via:[]}]};
let running;
if (runs('--parts-only')) try {
  await writeFile(join(root, 'a.txt'), 'old\n');
  await run('git', ['init', '-q', root]);
  await run('git', ['-C', root, 'add', 'a.txt']);
  await run('git', ['-C', root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'fixture']);
  await writeFile(join(root, 'a.txt'), 'new\n');
  running = await start(['--worktree']);
  const post = (path, value) => postJson(running.url, path, value);
  const review = await getJson(running.url, 'api/review');
  const comment = await post('api/comment', {op:'add',file_id:review.groups[0].files[0].id,side:'new',body:'Comment stays'});
  await post('api/message', { body: '**old plain stays**' });
  // parts の返信と発言はエージェントが kemi reply で書く（人間の発言と返信は body だけ）。保留して、復元した会話を読む。
  const id = (await readdir(join(state, 'kemi', 'sessions'))).find(name => name.endsWith('.endpoint')).slice(0, -9);
  const writes = [{ type: 'reply', comment_id: comment.id, parts }, { type: 'message', parts: [...parts, sequence, grid, flow, outside, collision, intrusion, framed, selfCall, decision, touching, longEnd, tallStart] }];
  await kemiOutput(binary, ['reply', id], { cwd: root, env: isolatedEnvironment(state), input: JSON.stringify({ writes }) });
  const paused = await stopKemi(running);
  assert.equal(paused.code, 130, paused.stderr);
  running = await start(['--resume', id]);
  await browser('open', running.url);
  await browser('network', 'har', 'start');
  await browser('find', 'role', 'button', 'click', '--name', 'Open the conversation');
  await wait(`document.body.textContent.includes('C survives')`);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('strong')).some(e=>e.textContent==='A begins')`), true);
  assert.equal(await evaluate(`document.body.textContent.includes('**old plain stays**')`), false);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('strong')).some(e=>e.textContent==='old plain stays')`), true);
  assert.equal(await evaluate(`document.body.textContent.includes('Image not loaded') && document.body.textContent.includes('https://example.invalid/ref.png')`), true);
  await browser('find', 'role', 'button', 'click', '--name', 'Copy code');
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.getAttribute('aria-label')==='Copied')`);
  const compose = 'Write to the agent about the whole review (Cmd/Ctrl+Enter to post)';
  await browser('find', 'placeholder', compose, 'click');
  await browser('clipboard', 'paste');
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('textarea')).find(e=>e.placeholder===${JSON.stringify(compose)}).value`), codeB.body);
  await browser('find', 'placeholder', compose, 'fill', '');
  const har = join(root, 'images.har'); await browser('network', 'har', 'stop', har);
  const traffic = JSON.parse(await readFile(har, 'utf8'));
  assert.equal(traffic.log.entries.filter(e => /example\.invalid|\/a\.png|\/html\.png|\/api\/image\//.test(e.request.url)).length, 0);
  console.log('PASS: restored plain/Markdown/code order and no image requests');
  // 失敗を仕込んでから、エージェントが新しい発言を書く。届いた発言は通常のパーツの描画の経路で描く。
  await evaluate(failRendering([lateA]));
  const reply = writes => kemiOutput(binary, ['reply', id], { cwd: root, env: isolatedEnvironment(state), input: JSON.stringify({ writes }) });
  await reply([{ type: 'message', parts: [{ type: 'text', body: lateA }, codeB, { type: 'text', body: '**C survives**' }] }]);
  await wait(`${failedPart(lateA)} !== undefined`);
  // 隣のパーツは同じ発言の中で描ける。
  assert.equal(await evaluate(`(()=>{const post=${failedPart(lateA)}.closest('section').parentElement;return post.textContent.includes('literal B') && Array.from(post.querySelectorAll('strong')).some(e=>e.textContent==='C survives')})()`), true);
  console.log('PASS: ordinary fetch failure preserves the complete original A and adjacent B/C');
  // 描けなかった本文は、通信が戻れば描ける。会話を閉じて開き直すと、並びを全部作り直す。描けなかった本文だけを
  // 頼み直して Markdown で描き、描けた本文（ほかの発言とパーツ）は頼み直さない。
  await evaluate(countRendering);
  await browser('find', 'role', 'button', 'click', '--name', 'Close', '--exact');
  await browser('find', 'role', 'button', 'click', '--name', 'Open the conversation');
  await wait(`${failedPart(lateA)} === undefined && Array.from(document.querySelectorAll('p')).some(p=>p.textContent==='A ends late' && Array.from(p.parentElement.querySelectorAll('strong')).some(e=>e.textContent==='A begins'))`);
  assert.deepEqual(await evaluate(`window.renderRequests`), [lateA], 'reopening asks again only for the body that could not be drawn');
  console.log('PASS: reopening draws the failed A as Markdown and asks again for nothing already drawn');
  await wait(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')==='Sequence operations')`);
  // 描けなかった図の理由と元の JSON は、写せるようにドラッグで選べる。本文に zoom 1.5 を掛けると会話の一覧は書く欄の上に
  // 1 行ほどしか見えず、元の JSON が書く欄の下に隠れるので、zoom を掛ける前に選ぶ。図は描き終わるまで描き直して上の高さが
  // 変わり、描けなかった図の pre も作り直すので、位置が落ち着いてから最初のキーの 1 行を測り、測った点が pre に当たることを
  // 確かめてからドラッグする。
  const original = `Array.from(document.querySelectorAll('pre')).find(e=>{try{return JSON.parse(e.textContent).title==='Label collision'}catch{return false}})`;
  await wait(`${original} !== undefined`);
  const span = await evaluate(`(async()=>{const frame=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));const measure=()=>{const pre=${original};pre.scrollIntoView({block:'start'});const node=pre.firstChild,text=node.textContent,start=text.indexOf('"'),end=text.indexOf(':',start)+1,r=document.createRange();r.setStart(node,start);r.setEnd(node,end);const b=Array.from(r.getClientRects()).filter(b=>b.width>0);return {pre,text:text.slice(start,end),lines:b.length,x:Math.round(b[0].left+1),y:Math.round(b[0].top+b[0].height/2),end:Math.round(b[0].right-1)}};let last=measure();for(let i=0;i<50;i++){await frame();await new Promise(r=>setTimeout(r,100));const now=measure();if(now.pre===last.pre&&now.x===last.x&&now.y===last.y&&now.end===last.end){window.dragTarget=now.pre;const {pre,...place}=now;return place}last=now}throw new Error('the original JSON of the failed diagram did not settle')})()`);
  assert.equal(span.lines, 1, `the dragged key sits on one line (${JSON.stringify(span)})`);
  assert.equal(await evaluate(`[[${span.x},${span.y}],[${span.end},${span.y}]].every(([x,y])=>document.elementFromPoint(x,y)===window.dragTarget)`), true, `both ends of the drag are on the original JSON (${JSON.stringify(span)})`);
  await browser('mouse', 'move', String(span.x), String(span.y)); await browser('mouse', 'down'); await browser('mouse', 'move', String(span.end), String(span.y)); await browser('mouse', 'up');
  assert.equal(await evaluate(`window.dragTarget===${original}`), true, 'the original JSON was not drawn again during the drag');
  assert.equal(await evaluate(`getSelection().toString()`), span.text, `dragging across the first key of the original JSON of a failed diagram selects that key (${JSON.stringify(span)})`);
  await evaluate(`getSelection().removeAllRanges();true`);
   await evaluate(`document.body.style.zoom='1.5';true`);
  console.log('PASS: the sequence diagram is drawn');
  await wait(`Array.from(document.querySelectorAll('svg.diagram')).some(e=>e.getAttribute('aria-label')==='Grid example')`);
  assert.equal(await evaluate(`(()=>{const svg=Array.from(document.querySelectorAll('svg.diagram')).find(e=>e.getAttribute('aria-label')==='Grid example');const label=Array.from(svg.querySelectorAll('text')).find(e=>e.textContent==='next').getBBox();const y=Number(svg.querySelector('line').getAttribute('y1'));return label.y>y||label.y+label.height<y})()`), true, 'a left-to-right grid edge label stays off its line');
  // 参照の無い grid 図でも、ラベルを開閉するボタンを含むなら、図は絵（img）ではなく名前付きのまとまりとして読まれ、
  // ボタンは支援技術に届く（img の子は読み上げの対象にならない）。
  const accessibility = await browser('snapshot');
  const treeLines = String(typeof accessibility === 'string' ? accessibility : accessibility.snapshot).split('\n');
  const gridLine = treeLines.findIndex(line => /- (group|image|img) "Grid example"/.test(line));
  const gridDepth = treeLines[gridLine]?.search(/\S/) ?? -1;
  const gridChildren = [];
  for (const line of treeLines.slice(gridLine + 1)) { if (line.search(/\S/) <= gridDepth) break; gridChildren.push(line.trim()); }
  assert.deepEqual({ role: treeLines[gridLine]?.trim().match(/^- (\S+)/)?.[1], button: gridChildren.some(line => line.startsWith(`- button "${'長いラベル'.repeat(30)}"`)) }, { role: 'group', button: true }, 'the grid with a label button is a named group that exposes the button');
  // 省略した長いラベルは、開いても閉じても、ポインタを乗せれば全文が出る（title）。
  const longGridLabel = '長いラベル'.repeat(30);
  const gridLabelTip = `Array.from(document.querySelectorAll('.part-grid [role="button"]')).filter(e=>e.getAttribute('aria-label')===${JSON.stringify(longGridLabel)}).map(e=>e.getAttribute('aria-expanded')+':'+(e.querySelector(':scope > title')?.textContent===${JSON.stringify(longGridLabel)}))`;
  assert.deepEqual(await evaluate(gridLabelTip), ['false:true'], 'the shortened grid label has its full text as a tooltip');
  await browser('find', 'role', 'button', 'click', '--name', longGridLabel);
  assert.equal(await evaluate(`document.body.textContent.includes(${JSON.stringify(longGridLabel)})`), true);
  assert.deepEqual(await evaluate(gridLabelTip), ['true:true'], 'the expanded grid label keeps its tooltip');
  await evaluate(`Array.from(document.querySelectorAll('.part-grid [role="button"]')).find(e=>e.getAttribute('aria-label')===${JSON.stringify(longGridLabel)}).focus();true`);
  await browser('press', 'Enter');
  assert.deepEqual(await evaluate(gridLabelTip), ['false:true'], 'the grid label collapsed again keeps its tooltip');
  assert.equal(await evaluate(`document.body.textContent.includes('Comment stays')`), true);
  const failures = await evaluate(`Array.from(document.querySelectorAll('pre')).map(e=>{try{return JSON.parse(e.textContent).title}catch{return null}}).filter(Boolean)`);
  assert.deepEqual(failures.sort(), ['Label collision','Outside canvas','Route intrusion'].sort());
  // 自己呼出しのラベルは次の登場人物へのメッセージと同じくらいの幅で折り返し、自分のライフラインの右から始まる。
  await wait(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')==='Self call label')`);
  const selfLabels = await evaluate(`(()=>{const svg=Array.from(document.querySelectorAll('svg[role="img"]')).find(e=>e.getAttribute('aria-label')==='Self call label');const lifelines=Array.from(svg.querySelectorAll('.explanation-lifeline')).map(l=>Number(l.getAttribute('x1'))).sort((a,b)=>a-b);const frame=svg.querySelector('[data-frame="loop"]').getBBox();return {width:Number(svg.getAttribute('width')),frameRight:frame.x+frame.width,labels:Array.from(svg.querySelectorAll('[data-message-label]')).map((t,i)=>{const b=t.getBBox();return {lines:t.querySelectorAll('tspan').length,x:b.x,width:b.width,height:b.height,lifeline:lifelines[i]}})}})()`);
  assert.equal(selfLabels.labels.length, 2);
  for (const label of selfLabels.labels) {
    assert.ok(label.lines <= 2 && label.width > label.height, `a long self call label is drawn in at most 2 lines, wider than tall (${JSON.stringify(label)})`);
    assert.ok(label.x >= label.lifeline && label.x + label.width <= selfLabels.width, `a self call label starts right of its own lifeline and stays in the drawing (${JSON.stringify(selfLabels)})`);
  }
  assert.ok(selfLabels.labels[1].x + selfLabels.labels[1].width <= selfLabels.frameRight, `a self call label in a loop stays inside the frame (${JSON.stringify(selfLabels)})`);
  console.log(`PASS: self call labels get the room of a message and stay right of their lifeline (${JSON.stringify(selfLabels)})`);
  const failedFrame = await evaluate(`(()=>{const pre=${original},surface=pre.closest('.part-diagram-surface'),reason=surface.querySelector('.part-failure');return {height:parseFloat(getComputedStyle(surface).height),limit:parseFloat(getComputedStyle(document.documentElement).fontSize)*22.5,scrolls:surface.scrollHeight>surface.clientHeight,inset:reason.getBoundingClientRect().left-surface.getBoundingClientRect().left}})()`);
  assert.ok(failedFrame.height <= failedFrame.limit + 1 && failedFrame.scrolls, `a failed diagram keeps the height of a diagram and scrolls its original JSON (${JSON.stringify(failedFrame)})`);
  assert.ok(failedFrame.inset >= 8, `the reason sits inside the frame, away from its border (${failedFrame.inset})`);
  for(const title of ['Alt and loop','Decision and return','Allowed contact and crossing','Long end label','Tall font start']) assert.equal(await evaluate(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')===${JSON.stringify(title)})`),true);
  await evaluate(`Array.from(document.querySelectorAll('[role="group"]')).find(e=>e.getAttribute('aria-label')==='Sequence operations diagram controls').focus();true`);
  const transform = () => evaluate(`Array.from(document.querySelectorAll('svg[role="img"]')).find(e=>e.getAttribute('aria-label')==='Sequence operations').style.transform`);
  const before = await transform(); await browser('press', 'ArrowRight'); assert.notEqual(await transform(), before);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).some(e=>(e.getAttribute('aria-label')??'').startsWith('Comment on ') && e.closest('.part-diagram, .part-grid'))`), false, 'reply diagrams have no comment button');
  assert.equal(await evaluate(`Boolean(document.querySelector('[aria-label="Sequence operations view tools"] [aria-label="Move right"], [aria-label="Sequence operations view tools"] [aria-label="Reset diagram"]'))`), false, 'inline reply diagrams have no pan or reset buttons');
   await browser('press', '+'); const zoomed = await transform();
  await browser('press', '0'); assert.notEqual(await transform(), zoomed);
  await evaluate(`window.diagramSource=Array.from(document.querySelectorAll('header')).find(e=>e.textContent.includes('Sequence operations')).parentElement.querySelector('[aria-label="Open diagram separately"]');window.diagramSource.click();true`);
  await wait(`document.querySelector('dialog')?.open`);
  // 閉じる操作は、ダイアログの右上（図の見出しの行の右端）の × に置く。
  const closePlace = await evaluate(`(()=>{const d=document.querySelector('dialog'),c=Array.from(d.querySelectorAll('button')).find(b=>b.getAttribute('aria-label')==='Close diagram'),h=d.querySelector('.part-diagram-head');const cb=c.getBoundingClientRect(),hb=h.getBoundingClientRect(),others=Array.from(h.querySelectorAll('button')).filter(b=>b!==c).map(b=>b.getBoundingClientRect().right);return {shared:c.classList.contains('dialog-close')&&!!c.querySelector('svg'),inHead:h.contains(c),rightmost:others.every(r=>r<=cb.left+1),gap:hb.right-cb.right}})()`);
  assert.equal(closePlace.inHead && closePlace.rightmost, true, `the close button is the last control of the diagram heading (${JSON.stringify(closePlace)})`);
  assert.ok(closePlace.shared && closePlace.gap < 24, `the close button is the shared × at the right end (${JSON.stringify(closePlace)})`);
  // ここでは本文に zoom を掛けているので、座標で押す操作は位置がずれる。ボタンを直接押す。
  await evaluate(`document.querySelector('dialog button[aria-label="Close diagram"]').click();true`);
  assert.equal(await evaluate(`document.activeElement===window.diagramSource`), true);
  // ダイアログの外（暗くした背景）を押しても閉じる。
  await evaluate(`window.diagramSource.click();true`);
  await wait(`document.querySelector('dialog')?.open`);
  await browser('mouse', 'move', '4', '4'); await browser('mouse', 'down'); await browser('mouse', 'up');
  await wait(`!document.querySelector('dialog')`);
  assert.equal(await evaluate(`document.activeElement===window.diagramSource`), true, 'closing from the backdrop returns the focus to the diagram');
  await evaluate(`const style=document.createElement('style');style.id='font-change';style.textContent='.explanation-diagram {font-size:400px!important;font-family:serif!important}';document.head.append(style);true`);
  await wait(`Array.from(document.querySelectorAll('pre')).some(e=>{try{return JSON.parse(e.textContent).title==='Sequence operations'}catch{return false}})`);
  assert.equal(await evaluate(`document.body.textContent.includes('C survives') && document.body.textContent.includes('Comment stays')`), true);
  await evaluate(`document.querySelector('#font-change').remove();document.body.style.zoom='1.25';true`);
  await wait(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')==='Sequence operations')`);
  // 1 行の箱が行の送り 18 より高いフォントでも、長いラベルの Start/End が収まる。ascent/descent を上書きした
  // フォントで行を高くする。元のフォントが見つからないと素通りするので、先に行の箱が 19 より高いことを確かめる。
  const tallTitles = ['Long end label', 'Tall font start'];
  const failedTitles = `Array.from(document.querySelectorAll('pre')).map(e=>{try{return JSON.parse(e.textContent).title}catch{return null}})`;
  await evaluate(`(()=>{for(const title of ${JSON.stringify(tallTitles)}) Array.from(document.querySelectorAll('svg[role="img"]')).find(e=>e.getAttribute('aria-label')===title).firstElementChild.setAttribute('data-before','1');const tall=document.createElement('style');tall.id='tall-font';tall.textContent='@font-face{font-family:"Tall";src:local("IPAGothic"),local("Liberation Sans"),local("DejaVu Sans"),local("FreeSans");ascent-override:115%;descent-override:35%} .explanation-diagram {font-family:"Tall"!important}';document.head.append(tall);return true})()`);
  const tallLineBox = await evaluate(`(async()=>{await document.fonts.load('14px "Tall"');const ns='http://www.w3.org/2000/svg';const svg=document.createElementNS(ns,'svg');svg.setAttribute('class','explanation-diagram');const text=document.createElementNS(ns,'text');text.setAttribute('dominant-baseline','text-before-edge');text.textContent='n';svg.append(text);document.body.append(svg);const height=text.getBBox().height;svg.remove();return height})()`);
  assert.ok(tallLineBox > 19, `the tall font is available (line box ${tallLineBox})`);
  await wait(`${JSON.stringify(tallTitles)}.every(title=>${failedTitles}.includes(title) || Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')===title && e.isConnected && e.firstElementChild && !e.querySelector('[data-before]')))`);
  assert.deepEqual(await evaluate(`${failedTitles}.filter(title=>${JSON.stringify(tallTitles)}.includes(title))`), [], 'long Start/End labels fit with a font whose line box is taller than the line step');
  await evaluate(`document.querySelector('#tall-font').remove();true`);
  console.log('PASS: grid full labels, real layout rejection, keyboard zoom/pan/fit, separate view return, font/zoom revalidation');
  await evaluate(failRendering([lateReplyA]));
  await reply([{ type: 'reply', comment_id: comment.id, parts: [{ type: 'text', body: lateReplyA }, codeB, { type: 'text', body: '**C survives**' }] }]);
  await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent.includes('Comment stays')).click();true`);
  await wait(`${failedPart(lateReplyA)} !== undefined`);
  assert.equal(await evaluate(`document.body.textContent.includes('Comment stays') && Array.from(${failedPart(lateReplyA)}.closest('section').parentElement.querySelectorAll('strong')).some(e=>e.textContent==='C survives')`),true);
  console.log('PASS: the same Part fallback preserves reply content and its comment');
  await browser('find', 'role', 'button', 'click', '--name', '‹ Conversation');
  await evaluate(`document.body.style.zoom='1';true`);
  await browser('set', 'viewport', '390', '900');
  await browser('find', 'role', 'button', 'click', '--name', 'Conversation (1 comment)');
  await wait(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')==='Sequence operations' && e.getClientRects().length)`);
  await evaluate(`window.diagramSource=Array.from(document.querySelectorAll('header')).find(e=>e.textContent.includes('Sequence operations')).parentElement.querySelector('[aria-label="Open diagram separately"]');window.diagramSource.click();true`);
  await wait(`document.querySelector('dialog')?.open`);
  // 狭い画面でも、図の題は 1 行を保ち、× は右上（題と同じ行の右端）に残る。操作は題の下へ回す。
  const narrowHead = await evaluate(`(()=>{const d=document.querySelector('dialog'),h=d.querySelector('.part-diagram-head'),t=h.querySelector('.part-metadata').getBoundingClientRect(),c=d.querySelector('button[aria-label="Close diagram"]').getBoundingClientRect(),hb=h.getBoundingClientRect();return {titleWidth:t.width,sameRow:Math.abs((c.top+c.bottom)/2-(t.top+t.bottom)/2)<12,gap:hb.right-c.right}})()`);
  assert.ok(narrowHead.titleWidth > 200 && narrowHead.sameRow && narrowHead.gap < 24, `390px: the title keeps its width and the × stays at its right (${JSON.stringify(narrowHead)})`);
  await browser('press', 'Escape');
  assert.equal(await evaluate(`!document.querySelector('dialog') && document.activeElement===window.diagramSource && document.activeElement.getClientRects().length>0`), true);
  console.log('PASS: Escape closes the separate diagram and returns to its source at 390px');
} finally {
  await close();
  if (running) await stopKemi(running);
}

if (runs('--navigation')) try {
  root = await temporaryDirectory('kemi-explanation-');
  state = await temporaryDirectory('kemi-explanation-state-');
  await writeFile(join(root, 'a.txt'), 'old\n');
  await run('git', ['init', '-q', root]);
  await run('git', ['-C', root, 'add', 'a.txt']);
  await run('git', ['-C', root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'fixture']);
  await writeFile(join(root, 'a.txt'), 'new\n');
  const ref = {type:'code',unit:null,group_id:'worktree',path:'a.txt',side:'new',start_line:null,end_line:null};
  await writeFile(join(root,'b.txt'),'another file\n');
  await writeFile(join(root,'skip.txt'),'x'.repeat(1_048_577));
  const sections = [{id:'intro',title:'Reading order',blocks:[{id:'first',part:{type:'text',body:bodyA},references:[]},...Array.from({length:12},(_,i)=>({id:`context-${i}`,part:{type:'text',body:`Context paragraph ${i}\n\n${'Reader context. '.repeat(40)}`},references:[]}))]},
    {id:'middle',title:'Middle section',blocks:[{id:'headings',part:{type:'text',body:'## Sub heading one\n\nUnder the first sub heading.\n\n### Sub heading two\n\nUnder the second sub heading.\n\n```\ncopy me\n```'},references:[]},{id:'code',part:codeB,references:[ref,{...ref,path:'b.txt'}]},{id:'last',part:{type:'text',body:'**C survives**'},references:[]},{id:'diagram',part:sequence,references:[]}]}];
  await writeFile(join(root, 'explanation.json'), JSON.stringify({sections}));
  running = await start(['--worktree','--explanation',join(root,'explanation.json')]);
  await browser('set','viewport','1280','900');
  await browser('open','about:blank');await browser('network','har','start');
  await browser('open',running.url);
  await wait(`document.body.textContent.includes('C survives')`);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent==='Explanation' && e.getAttribute('aria-pressed')==='true')`),true);
  // コードのパートにも、Markdown のコードブロックにも、Conversation と同じく右上に Copy code がある。
  await wait(`Array.from(document.querySelectorAll('#explanation-document pre code')).some(e=>e.textContent.includes('copy me'))`);
  const copyButtons = `Array.from(document.querySelectorAll('#explanation-document button')).filter(e=>e.getAttribute('aria-label')==='Copy code' && e.getClientRects().length)`;
  assert.ok(await evaluate(`${copyButtons}.length`) >= 2, 'the code part and the Markdown code block each show Copy code');
  await evaluate(`window.__kemiCopied = []; navigator.clipboard.writeText = async (text) => { window.__kemiCopied.push(text); }; ${copyButtons}.find(e=>e.closest('pre, .part-code-frame')?.textContent.includes('copy me') || e.parentElement.textContent.includes('copy me')).click(); true`);
  await wait(`window.__kemiCopied.length === 1`);
  assert.equal(await evaluate(`window.__kemiCopied[0]`), 'copy me', 'Copy code copies the code of its block');
  const initialHar=join(root,'initial.har');await browser('network','har','stop',initialHar);
  const initialRequests=JSON.parse(await readFile(initialHar,'utf8')).log.entries;
  assert.equal(initialRequests.filter(e=>e.request.url.includes('/api/file/')).length,0,'opening Explanation does not precompute Code content');
  // 人間の追加要件: 説明だけの幅調整。内部DOM名ではなく操作と実幅を観測する。
  const contentsWidth = () => evaluate(`Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='Explanation contents').getBoundingClientRect().width`);
  const separator = `Array.from(document.querySelectorAll('[role="separator"]')).find(e=>e.getClientRects().length)`;
  assert.equal(await evaluate(`Boolean(${separator})`), true, 'Explanation contents can be resized');
  const initialContentsWidth = await contentsWidth();
  await evaluate(`${separator}.focus();true`);await browser('press','ArrowRight');
  assert.ok(await contentsWidth() > initialContentsWidth, 'keyboard expands the contents');
  await browser('press','End');const maxContentsWidth = await contentsWidth();
  await browser('press','ArrowRight');assert.equal(await contentsWidth(), maxContentsWidth, 'maximum width is clamped');
  await browser('press','Home');const minContentsWidth = await contentsWidth();
  await browser('press','ArrowLeft');assert.equal(await contentsWidth(), minContentsWidth, 'minimum width is clamped');
  assert.ok(minContentsWidth < initialContentsWidth && maxContentsWidth > initialContentsWidth);
  const resizeBox = await evaluate(`(()=>{const r=${separator}.getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);
  await browser('mouse','move',String(resizeBox.x),String(resizeBox.y));await browser('mouse','down');
  await browser('mouse','move',String(resizeBox.x+60),String(resizeBox.y));await browser('mouse','up');
  assert.ok(await contentsWidth() > minContentsWidth, 'pointer expands the contents');
  // 左のペインは境界のボタンで畳め、同じボタンで畳む前の幅に戻る。
  const widthBeforeCollapse = await contentsWidth();
  const mainLeft = () => evaluate(`document.querySelector('main').getBoundingClientRect().left`);
  const mainLeftBeforeCollapse = await mainLeft();
  await browser('find','role','button','click','--name','Hide the side pane');
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='Explanation contents').getClientRects().length`), 0, 'the contents are hidden while collapsed');
  assert.ok(await mainLeft() < mainLeftBeforeCollapse - 100, 'the document takes the room of the collapsed contents');
  await browser('find','role','button','click','--name','Show the side pane');
  assert.equal(await contentsWidth(), widthBeforeCollapse, 'the contents come back at the width before collapsing');
  await browser('find','role','button','click','--name','Code','--exact');
  const codeTreeWidth = await evaluate(`Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='File tree').getBoundingClientRect().width`);
  await browser('find','role','button','click','--name','Explanation','--exact');
  await evaluate(`${separator}.focus();true`);await browser('press','End');
  await browser('find','role','button','click','--name','Code','--exact');
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='File tree').getBoundingClientRect().width`), codeTreeWidth);
  // ファイルツリーも同じ境界で幅を変えられ、読み込み直しても幅が残る。説明の目次の幅は変わらない。
  const treeWidth = () => evaluate(`Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='File tree').getBoundingClientRect().width`);
  await evaluate(`${separator}.focus();true`);await browser('press','ArrowRight');
  assert.equal(await treeWidth(), codeTreeWidth + 20, 'keyboard expands the file tree');
  await browser('reload');
  await browser('wait','--fn',`Boolean(Array.from(document.querySelectorAll('aside')).find(e=>e.getAttribute('aria-label')==='Explanation contents')?.getClientRects().length)`);
  assert.equal(await contentsWidth(), maxContentsWidth, 'the contents width is remembered and the file tree does not change it');
  await browser('find','role','button','click','--name','Code','--exact');
  assert.equal(await treeWidth(), codeTreeWidth + 20, 'the file tree width is remembered across a reload');
  await evaluate(`${separator}.focus();true`);await browser('press','ArrowLeft');
  await browser('find','role','button','click','--name','Explanation','--exact');
  await evaluate(`${separator}.focus();true`);await browser('press','Home');
  console.log('PASS: contents and file tree resize by keyboard/pointer, both clamps, collapse, widths kept per view and across a reload');
  // 畳まない文書と目次を、1280px・390px と light・dark の 4 通りで見る。テーマは画面のボタンで切り替える。
  const artifacts = resolve('.agents/artifacts'); await mkdir(artifacts, { recursive: true });
  const readingRegion = `document.querySelector('[aria-label="Explanation"][role="region"]')`;
  const setTheme = async name => {
    for (let attempt = 0; attempt < 6; attempt++) {
      if ((await evaluate(`document.querySelector('#btn-theme').title`)).startsWith(`Theme: ${name} `)) return;
      await browser('click', '#btn-view');
      await browser('click', '#btn-theme');
      await browser('press', 'Escape');
    }
    throw new Error(`theme ${name} not reached`);
  };
  const goTo = async label => {
    if (await evaluate(`innerWidth<720`)) {
      await browser('find','role','button','click','--name','Open file tree');
      await wait(`document.querySelector('[aria-label="Explanation contents"]').getBoundingClientRect().left>=-1`);
    }
    await browser('find','role','button','click','--name',`Go to ${label}`,'--exact');
    await frames();
  };
  const readingLayout = async (width, theme) => {
    assert.equal(await evaluate(`${readingRegion}.querySelectorAll('details, summary').length`), 0, `${width}/${theme}: sections cannot be collapsed`);
    assert.equal(await evaluate(`Array.from(${readingRegion}.querySelectorAll('section[aria-labelledby]')).every(e=>{const c=getComputedStyle(e);return ['Top','Right','Bottom','Left'].every(side=>c['border'+side+'Width']==='0px') && c.outlineStyle==='none' && c.backgroundColor==='rgba(0, 0, 0, 0)'})`), true, `${width}/${theme}: sections have no frame`);
    assert.equal(await evaluate(`Array.from(${readingRegion}.querySelectorAll('section[aria-labelledby] > header')).every(e=>getComputedStyle(e).borderBottomWidth!=='0px' && /^\\d+$/.test(e.querySelector('span').textContent))`), true, `${width}/${theme}: numbered headings are underlined`);
    await goTo('Middle section');
    assert.ok(await evaluate(`Math.abs(Array.from(${readingRegion}.querySelectorAll('section[aria-labelledby]')).find(e=>e.querySelector('h2')?.textContent==='Middle section').getBoundingClientRect().top-${readingRegion}.getBoundingClientRect().top)<60`), `${width}/${theme}: contents move to the section`);
    await evaluate(`${readingRegion}.scrollTop=0;true`); await frames();
    await browser('screenshot', join(artifacts, `explanation-reading-${width}-${theme}.png`));
  };
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.getAttribute('aria-label')==='Go to Sub heading one')`);
  await setTheme('light'); await readingLayout(1280, 'light');
  await setTheme('dark'); await readingLayout(1280, 'dark');
  await browser('set','viewport','390','900'); await readingLayout(390, 'dark');
  await browser('set','viewport','1280','900'); await setTheme('light');
  await browser('set','viewport','390','900'); await readingLayout(390, 'light');
  await browser('set','viewport','1280','900');
  const indent = await evaluate(`(()=>{const item=label=>Array.from(document.querySelectorAll('button')).find(e=>e.getAttribute('aria-label')==='Go to '+label);return [item('Middle section'),item('Sub heading one'),item('Sub heading two')].map(e=>parseFloat(getComputedStyle(e).paddingLeft))})()`);
  assert.ok(indent[1] > indent[0] && indent[1] === indent[2], `Markdown headings are listed one step indented at every level (${indent})`);
  await goTo('Sub heading two');
  assert.ok(await evaluate(`(()=>{const h=Array.from(document.querySelectorAll('h3')).find(e=>e.textContent==='Sub heading two');return Math.abs(h.getBoundingClientRect().top-${readingRegion}.getBoundingClientRect().top)<60})()`), 'a sub heading item moves to the heading');
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('button[aria-current="location"]')).map(e=>e.getAttribute('aria-label')).join()`), 'Go to Sub heading two', 'the item at the reading position is shown');
  // 背の高い窓では、最後の見出しは一番下まで読んでも読み位置まで上がらない。
  await browser('set','viewport','1280','2400'); await frames();
  await evaluate(`${readingRegion}.scrollTop=${readingRegion}.scrollHeight;true`); await frames();
  const lastTop = await evaluate(`(()=>{const items=Array.from(document.querySelectorAll('#explanation-toc [data-toc-target]'));return document.getElementById(items.at(-1).dataset.tocTarget).getBoundingClientRect().top-${readingRegion}.getBoundingClientRect().top})()`);
  assert.ok(lastTop > 80, `the last heading stays below the reading position at the end (${lastTop})`);
  assert.equal(await evaluate(`(()=>{const items=Array.from(document.querySelectorAll('#explanation-toc [data-toc-target]'));return items.at(-1).getAttribute('aria-current')})()`), 'location', 'reading to the end shows the last contents item even when its heading cannot reach the top');
  await goTo('Middle section'); await frames();
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('button[aria-current="location"]')).map(e=>e.getAttribute('aria-label')).join()`), 'Go to Middle section', 'an item chosen in the contents stays shown even when the move reaches the end');
  await browser('set','viewport','1280','900');
  const codeOnly = ['#btn-unified','#btn-split','#btn-wrap','#chip-focus','#chip-sort'];
  const shown = selectors => evaluate(`${JSON.stringify(selectors)}.map(s=>{const e=document.querySelector(s);return !!e && e.getClientRects().length>0})`);
  assert.deepEqual(await shown(codeOnly), codeOnly.map(()=>false), 'the explanation view does not offer the Code-only display controls');
  assert.deepEqual(await shown(['#btn-view','#btn-finish']), [true,true], 'display and verdict menus remain available');
  await browser('find','role','button','click','--name','Code','--exact');
  await wait(`document.body.dataset.reviewView==='code'`);
  assert.deepEqual(await shown(codeOnly), codeOnly.map(()=>true), 'the Code view offers its display controls');
  await browser('find','role','button','click','--name','Explanation','--exact');
  await wait(`document.body.dataset.reviewView==='explanation'`);
  // 説明の見方でも ? で一覧を開け、コードの見方のキーであることを添える（R-KEYS）。
  await evaluate(`document.activeElement.blur();true`);
  await browser('press','?');
  await wait(`!document.querySelector('#modal').hidden`);
  assert.ok(await evaluate(`document.querySelector('#modal-body').textContent.includes('These keys work in the Code view.')`), 'the list says the keys are for the Code view');
  await browser('press','Escape');
  await wait(`document.querySelector('#modal').hidden`);
  console.log('PASS: 1280/390 light/dark sections without collapse or frame, numbered underlined headings, contents navigation, indented Markdown headings and the current item');
  const review = await getJson(running.url, 'api/review');
  const id = (await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
  const cli = (...args)=>kemiOutput(binary,args,{cwd:root,env:isolatedEnvironment(state)});
  const context=async()=>JSON.parse(await cli('explain',id,'--context'));
  const update=async(sections,base=review.diff_display_version)=>{
    const current=await context();
    await writeFile(join(root,'update.json'),JSON.stringify({expected_revision:current.explanation_revision,base_display_version:base,sections}));
    return JSON.parse(await cli('explain',id,'--file',join(root,'update.json')));
  };
  // 画面に出る版で確かめる。読んでいる版は説明の見方の状態の行（Revision n）に、コードの表示の版は、説明の基点と
  // 食い違うときだけ知らせ（更新のボタンと状態の行）に Code <版> として出る（合っていれば知らせは無い）。
  const d1=review.diff_display_version;
  const statusText=`document.querySelector('#explanation-status').textContent`;
  const updateText=`document.querySelector('#explanation-update').textContent`;
  const shownCode=version=>`${statusText}.includes(${JSON.stringify(`/ Code ${version}`)})`;
  const reading=revision=>`${statusText}.includes(${JSON.stringify(`Revision ${revision}`)})`;
  const noMismatch=`!/different display version|not loaded/.test(${statusText})`;
  const comments=async()=>(await getJson(running.url,'api/review')).comments;
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('p')).some(e=>e.checkVisibility() && /fixed file contents|proof/.test(e.textContent))`),false);
  await browser('find','text','About the explanation base','click');
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('p')).some(e=>e.checkVisibility() && /not fixed file contents/.test(e.textContent) && /proof/.test(e.textContent))`),true);
  await browser('find','role','button','click','--name','Go to Middle section','--exact');
  await selectText(`document.querySelector('[data-explanation-block="first"] .part-markdown strong').firstChild`, 0, 1);
  await browser('press','c');
  await browser('find','label','Comment on Reading order','fill','Question before correction');
  await browser('find','role','button','click','--name','Add comment');
  await wait(`document.body.textContent.includes('Question before correction')`);
  assert.deepEqual(await evaluate(`(()=>{const item=Array.from(document.querySelectorAll('button')).find(e=>e.getAttribute('aria-label')==='Go to Reading order');return {shown:item.innerText.trim().split(/\\s+/).at(-1),described:/^1 \\S/.test(document.getElementById(item.getAttribute('aria-describedby')).textContent)}})()`), {shown:'1',described:true}, 'the commented section shows its count and describes it in words');
  assert.deepEqual(await evaluate(`(()=>{const item=Array.from(document.querySelectorAll('button')).find(e=>e.getAttribute('aria-label')==='Go to Middle section');return {shown:item.innerText.trim().split(/\\s+/).at(-1),described:document.getElementById(item.getAttribute('aria-describedby')).textContent}})()`), {shown:'section',described:''}, 'a section without comments shows and describes no count');
  await browser('find','role','button','click','--name','Open the conversation');
  await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent.includes('Question before correction')).click();true`);
  await browser('find','placeholder','Reply (Cmd/Ctrl+Enter to send)','fill','Existing reply stays');
  await browser('find','role','button','click','--name','Reply','--exact');
  await wait(`document.body.textContent.includes('Existing reply stays')`);
  const beforeEdit=(await getJson(running.url, 'api/review')).comments[0];
  await browser('find','role','button','click','--name','Edit','--exact');
  await browser('find','label','Comment','fill','Question remains','--exact');
  await browser('find','role','button','click','--name','Save','--exact');
  await wait(`!Array.from(document.querySelectorAll('textarea')).some(e=>e.getAttribute('aria-label')==='Comment') && document.body.textContent.includes('Question remains')`);
  const afterEdit=(await getJson(running.url, 'api/review')).comments[0];
  assert.equal(afterEdit.body,'Question remains');
  assert.deepEqual(afterEdit,{...beforeEdit,body:'Question remains'});
  assert.equal(await evaluate(`document.body.textContent.includes('Existing reply stays')`),true);
  console.log('PASS: UI correction keeps the same comment ID, original revision/block/full quote and existing replies');
  await browser('find','role','button','click','--name','Close','--exact');
  await browser('find','role','button','click','--name','Go to Middle section','--exact');
  await evaluate(`window.readingDocument=document.querySelector('[aria-label="Explanation"][role="region"]');window.originalTop=readingDocument.scrollTop;true`);
  assert.ok(await evaluate('originalTop>0'));
  // 版 1 の基点（D1）とコードの表示の版が同じ。
  assert.equal(await evaluate(`${reading(1)} && ${noMismatch}`),true);
  // ブロックの参照をキーボードで押すと、押した参照は隠れた本文の中に残るので、フォーカスは Back to explanation へ移る。
  await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent==='Code a.txt (new)').focus();true`);
  await browser('press','Enter');
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent==='Code' && e.getAttribute('aria-pressed')==='true')`);
  await wait(`document.activeElement?.getAttribute('aria-label')==='Back to explanation'`,3000).catch(()=>{});
  assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Back to explanation'},'focus moves from the block reference to Back to explanation');
  // 説明へのコメントはファイルに属さない（第三の対象）ので、コードの見方のファイルの札にも行の札にも出ない。
  await wait(`document.querySelector('#file-header')?.textContent.includes('a.txt') && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('new'))`);
  assert.deepEqual(await evaluate(`['#floating-threads','#diff-area'].filter(s=>document.querySelector(s).textContent.includes('Question remains'))`),[],'a comment on the explanation is not shown on the file in Code');
  await update([{...sections[0],title:'Renamed heading'},sections[1]]);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 2'))`);
  // 知らせに食い違いが出ない: 説明を更新してもコードの表示の版は D1 のまま。
  assert.equal(await evaluate(updateText),'Open explanation revision 2');
  await browser('find','role','button','click','--name','Back to explanation');
  assert.equal(await evaluate(`readingDocument.scrollTop===window.originalTop && ${reading(1)} && readingDocument.textContent.includes('Reading order') && !readingDocument.textContent.includes('Renamed heading')`),true);
  await browser('find','role','button','click','--name','Open explanation revision 2');
  await wait(`document.body.textContent.includes('Renamed heading')`);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('article')).some(e=>e.textContent.includes('Question remains'))`),true);
  // 版 3 は、まだ描いていない本文のブロックを 1 つ足したもの（ほかのブロックは変えないので、コメントは outdated にならない）。
  await evaluate(failRendering([lateA]));
  await update([{...sections[0],blocks:[sections[0].blocks[0],{id:'late',part:{type:'text',body:lateA},references:[]},...sections[0].blocks.slice(1)]},sections[1]]);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 3'))`);
  // コメントの入力欄を開いたまま別の版を開くと、入力欄は閉じる（本文と一緒に消えて、開いたままの扱いで残らない）。
  await selectText(`document.querySelector('[data-explanation-block="first"] .part-markdown strong').firstChild`, 0, 1);
  await browser('press','c');
  await browser('find','label','Comment on Renamed heading','fill','Draft while the revision changes');
  await browser('find','role','button','click','--name','Open explanation revision 3');
  await wait(`${failedPart(lateA)} !== undefined`);
  assert.equal(await evaluate(`(await import(new URL('assets/features/explanation.js',location.href))).closeExplanationEditor()`),false,'opening another revision closes the comment input');
  assert.equal(await evaluate(`document.body.textContent.includes('Question remains') && document.body.textContent.includes('literal B') && Array.from(document.querySelectorAll('strong')).some(e=>e.textContent==='C survives')`),true);
  // AだけがCodeをD2へ取り込む。別tab BはD1の一覧を持ち続ける。
  await browser('tab','new',running.url);
  await wait(`document.body.textContent.includes('C survives')`);
  assert.equal(await evaluate(`${reading(3)} && ${noMismatch}`),true);
  await browser('tab','t1');
  await browser('find','role','button','click','--name','Code','--exact');
  await writeFile(join(root,'a.txt'),'new\nfrom the agent\n');
  await wait(`document.querySelector('#update-badge')?.checkVisibility()`);
  await browser('find','role','button','click','--name','Update available','--exact');
  await wait(`Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('from the agent'))`);
  const d2=(await context()).diff_display_version;
  assert.notEqual(d2,review.diff_display_version);
  await update(sections,d2);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 4'))`);
  // A のコードは D2 を取り込んだので、D2 を基点にした版 4 の知らせに食い違いが無い。
  assert.equal(await evaluate(updateText),'Open explanation revision 4');
  await browser('tab','t2');
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 4') && e.textContent.includes('different display version'))`);
  assert.equal(await evaluate(`${updateText}.includes(${JSON.stringify(`(${d2} / Code ${d1})`)}) && ${reading(3)}`),true);
  await browser('find','role','button','click','--name','Open explanation revision 4');
  // 通知の取りこぼしからの読み直しには画面の入口が無いので、受け口（app.js の onMissed と同じ 2 つ）を直接呼ぶ。
  await evaluate(`window.fetchCount=0;const original=window.fetch;window.fetch=(...args)=>{if(String(args[0]).includes('api/review'))fetchCount++;return original(...args)};const app=await import(new URL('assets/features/explanation.js',location.href));await app.receiveExplanation(null);const agent=await import(new URL('assets/features/agent.js',location.href));agent.receiveMissed();true`);
  await wait(`window.fetchCount>0`);
  assert.equal(await evaluate(`${reading(4)} && ${shownCode(d1)}`),true);
  await evaluate(`document.body.style.zoom='1.25';true`);
  assert.equal(await evaluate(`${shownCode(d1)} && Array.from(document.querySelectorAll('p')).some(e=>e.textContent.includes('Explanation for a different display version'))`),true);
  await evaluate(`document.body.style.zoom='1';true`);
  await wait(`Array.from(document.querySelectorAll('svg[role="img"]')).some(e=>e.getAttribute('aria-label')==='Sequence operations')`);
  await evaluate(`const style=document.createElement('style');style.id='explanation-font-probe';style.textContent='.explanation-diagram {font-size:400px!important;font-family:serif!important}';document.head.append(style);true`);
  await wait(`Array.from(document.querySelectorAll('pre')).some(e=>{try{return JSON.parse(e.textContent).title==='Sequence operations'}catch{return false}})`);
  assert.equal(await evaluate(`${shownCode(d1)} && ${reading(4)} && Array.from(document.querySelectorAll('p')).some(e=>e.textContent.includes('Explanation for a different display version'))`),true);
  await evaluate(`document.querySelector('#explanation-font-probe').remove();true`);
  await browser('set','viewport','390','900');
  await browser('find','role','button','click','--name','Code a.txt (new)','--exact');
  await browser('find','role','button','click','--name','Back to explanation');
  assert.equal(await evaluate(`${reading(4)} && document.querySelector('[aria-label="Explanation"][role="region"]').checkVisibility() && document.querySelector('#explanation-status').checkVisibility()`),true);
  await browser('find','role','button','click','--name','Open file tree');
  await wait(`document.querySelector('[aria-label="Explanation contents"]').getBoundingClientRect().left>=-1`);
  await browser('find','role','button','click','--name','Go to Middle section','--exact');
  // Conversationの下書きと旧引用は、説明更新と見方の変更をまたいで保持する。
  await browser('find','role','button','click','--name','Conversation (1 comment)');
  await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent.includes('Question remains')).click();true`);
  await browser('find','placeholder','Reply (Cmd/Ctrl+Enter to send)','fill','Draft across views');
  await update([sections[1]],d2);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 5'))`);
  await wait(`document.body.textContent.includes('Outdated explanation block')`);
  assert.equal(await evaluate(`Array.from(document.querySelectorAll('textarea')).some(e=>e.value==='Draft across views')`),true);
  assert.deepEqual((await getJson(running.url,'api/review')).groups.flatMap(g=>g.files).filter(f=>f.seen).map(f=>f.path),[],'no file is marked seen');
  assert.equal((await comments())[0].explanation.revision,1);
  await browser('find','role','button','click','--name','Close','--exact');
  await browser('find','role','button','click','--name','Open explanation revision 5');
  await update(sections,d2);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 6'))`);
  await browser('find','role','button','click','--name','Open explanation revision 6');
  await wait(`Array.from(document.querySelectorAll('article')).some(e=>e.textContent.includes('Question remains'))`);
  assert.equal((await comments())[0].outdated,false);
  await unlink(join(root,'b.txt'));
  await browser('find','role','button','click','--name','Code b.txt (new)','--exact');
  await wait(`document.querySelector('#overlay-card')?.textContent.includes('Reference unavailable for this display version')`);
  await browser('find','role','button','click','--name','Close','--exact');
  await browser('find','role','button','click','--name','Back to explanation');
  await unlink(join(root,'explanation.json'));
  await stopKemi(running);
  running=await start(['--resume',id]);await browser('open',running.url);
  await wait(`document.querySelector('[aria-label="Explanation"][role="region"]')?.checkVisibility()`);
  const frozen=await context();
  assert.equal(frozen.diff_display_version,review.diff_display_version);
  assert.equal(frozen.explanation.base_display_version,d2);
  assert.equal(frozen.explanation_revision,6);
  await wait(`document.body.textContent.includes('Explanation for a different display version')`);
  const restored=(await comments())[0].explanation;
  assert.equal(restored.revision,1);assert.equal(restored.quote.block.part.body,bodyA);
  // 既知の旧基点で受理した未知対象・未知行数・消えた行は画面の一覧で理由を出す。
  await update([{id:'unavailable',title:'Unavailable targets',blocks:[{id:'targets',part:{type:'text',body:'Unavailable links'},references:[
    {...ref,path:'missing.txt'}, {...ref,start_line:2,end_line:3}, {...ref,path:'skip.txt',start_line:1,end_line:1}
  ]}]}],d2);
  await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 7'))`);
  await browser('find','role','button','click','--name','Open explanation revision 7');
  await browser('find','role','button','click','--name','Code missing.txt (new)','--exact');
  await wait(`document.body.textContent.includes('Reference unavailable for this display version')`);
  await browser('find','role','button','click','--name','Close','--exact');
  await browser('find','role','button','click','--name','Code skip.txt:1–1 (new)','--exact');
  await wait(`document.body.textContent.includes('line count is unknown')`);
  await browser('find','role','button','click','--name','Close','--exact');
  await browser('find','role','button','click','--name','Code','--exact');
  await browser('find','role','button','click','--name','Explanation','--exact');
  await browser('find','role','button','click','--name','Code a.txt:2–3 (new)','--exact');
  await wait(`document.body.textContent.includes('requested lines are no longer present')`);
  assert.equal(await evaluate(`document.querySelector('[aria-label="Explanation"][role="region"]').checkVisibility() && ${shownCode(d1)}`),true);
  console.log('PASS: initial Explanation, base details, old reading position, unchanged comments, no explanation comment on the Code file, isolated Part fallback, two-screen Code tokens, missed notification recovery and 390px reference return');
  console.log('PASS: non-live process resume without the explanation input restores frozen Code, unchanged full quote and explanation base; unavailable/unknown/out-of-range references stay on the explanation with a reason');
} finally {
  await close();
  if (running) await stopKemi(running);
}

if (runs('--live-navigation')) {
  root=await temporaryDirectory('kemi-explanation-live-');
  state=await temporaryDirectory('kemi-explanation-live-state-');
  const dev=createServer((req,res)=>{res.setHeader('Content-Type','text/html');res.end(`<html><body><h1>${req.url}</h1><a href="/other?one=1">Other page</a></body></html>`)});
  await new Promise(resolve=>dev.listen(0,'127.0.0.1',resolve));
  const url=`http://127.0.0.1:${dev.address().port}/`;
  try {
    await writeFile(join(root,'a.txt'),'old\n');
    await run('git',['init','-q',root]);await run('git',['-C',root,'add','a.txt']);
    await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
    await writeFile(join(root,'a.txt'),'new\n');
    running=await start(['--live',url]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`document.querySelector('#live-stage')?.checkVisibility()`);
    assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent==='Explanation').disabled`),true);
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    const cli=(...args)=>kemiOutput(binary,args,{cwd:root,env:isolatedEnvironment(state)});
    const context=async()=>JSON.parse(await cli('explain',id,'--context'));
    const initial=await context();
    // 通常のPage操作で辿ったページを登録し、Code世代は変えない。
    // ページの中で別のページへ移る（ページのリンクを辿るのと同じ）。
    await evaluate(`(()=>{const frame=document.querySelector('#live-stage .lv-pane[data-side="live"] .lv-frame');frame.src=new URL('/other?one=1',frame.src).href;return true})()`);
    await wait(`document.querySelector('#live-stage')?.textContent.includes('/other?one=1')`);
    let map;
    for(let attempt=0;attempt<50;attempt++) {map=await context();if(map.references.pages.some(p=>p.url==='/other?one=1'))break;await new Promise(r=>setTimeout(r,50));}
    assert.ok(map.references.pages.some(p=>p.url==='/other?one=1'));assert.equal(map.diff_display_version,initial.diff_display_version);
    const sections=[{id:'live',title:'Page explanation',blocks:[{id:'page',part:{type:'text',body:'Page link'},references:[{type:'page',url:'/other?one=1'}]}]}];
    await writeFile(join(root,'update.json'),JSON.stringify({expected_revision:0,base_display_version:initial.diff_display_version,sections}));
    await cli('explain',id,'--file',join(root,'update.json'));
    await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 1'))`);
    assert.equal(await evaluate(`document.querySelector('#live-stage').checkVisibility()`),true);
    await browser('find','role','button','click','--name','Open explanation revision 1');
    await wait(`document.querySelector('[aria-label="Explanation"][role="region"]').checkVisibility()`);
    assert.equal(await evaluate(`document.querySelector('[aria-label="Review view"]').querySelectorAll('[aria-pressed="true"]').length`),1);
    await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent==='Page /other?one=1').focus();true`);
    await browser('press','Enter');
    await wait(`document.querySelector('#live-stage').checkVisibility()`);
    await wait(`document.activeElement?.getAttribute('aria-label')==='Back to explanation'`,3000).catch(()=>{});
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Back to explanation'},'focus moves from the Page reference to Back to explanation');
    await browser('find','role','button','click','--name','Back to explanation');
    await browser('set','viewport','390','900');
    await browser('find','role','button','click','--name','Page /other?one=1','--exact');
    await browser('find','role','button','click','--name','Back to explanation');
    assert.equal(await evaluate(`document.querySelector('[aria-label="Explanation"][role="region"]').checkVisibility()`),true);
    console.log('PASS: live starts on Page without explanation, mid-review addition does not steal the view, Page registration keeps the Code generation and reference return works at 1280/390px');
    await stopKemi(running);
    // liveの保留は説明だけでも残り、新しいscan後も旧基点を保持する。
    running=await start(['--resume',id]);await browser('open',running.url);
    await wait(`document.querySelector('[aria-label="Explanation"][role="region"]')?.checkVisibility()`);
    const restored=await context();
    assert.equal(restored.explanation_revision,1);assert.notEqual(restored.diff_display_version,initial.diff_display_version);
    assert.equal(restored.explanation.base_display_version,initial.diff_display_version);
    await wait(`document.body.textContent.includes('Explanation for a different display version')`);
    console.log('PASS: actual live process suspend/resume keeps explanation revision/base and displays the new scan mismatch');
    // 狭い画面では、見方を切り替えても会話を開いたときだけ渡す操作が出る。
    await stopKemi(running);
    const handSections=[{id:'handoff',title:'Handoff explanation',blocks:[{id:'question',part:{type:'text',body:'Explain before handing'},references:[]}]}];
    await writeFile(join(root,'initial-explanation.json'),JSON.stringify({sections:handSections}));
    running=await start(['--live',url,'--explanation',join(root,'initial-explanation.json')]);
    await browser('open',running.url);
    await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent==='Explanation' && e.getAttribute('aria-pressed')==='true')`);
    const visibleHand=`Array.from(document.querySelectorAll('button')).filter(e=>e.textContent.includes('Hand to agent') && e.checkVisibility())`;
    assert.equal(await evaluate(`${visibleHand}.length`),0);
    for(const view of ['Page','Explanation','Code','Explanation']) {
      await browser('find','role','button','click','--name',view,...(view==='Code'?[]:['--exact']));
      assert.equal(await evaluate(`${visibleHand}.length`),0,`${view} leaves the page clear`);
      await browser('click','#btn-comments');
      assert.equal(await evaluate(`${visibleHand}.length`),1);
      await browser('click','#cv-close');
    }
    await selectText(`document.querySelector('[data-explanation-block="question"] .part-markdown p').firstChild`, 0, 7);
    await browser('press','c');
    await browser('find','label','Comment on Handoff explanation','fill','A question to hand from Explanation');
    await browser('find','role','button','click','--name','Add comment');
    await wait(`document.body.textContent.includes('A question to hand from Explanation')`);
    const handId=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint') && name.slice(0,-9)!==id).slice(0,-9);
    const waiting=cli('wait',handId,'--timeout','30');
    await browser('click','#btn-comments');
    await wait(`${visibleHand}.some(e=>!e.disabled)`);
    await browser('find','role','button','click','--name','Hand to agent');
    const handed=JSON.parse(await waiting).events.filter(e=>e.type==='handed').flatMap(e=>e.comments.map(c=>c.comment));
    assert.equal(handed.length,1);
    assert.equal(handed[0].target_type,'explanation');
    assert.equal(handed[0].body,'A question to hand from Explanation');
    console.log('PASS: at 390px all views offer handoff in Conversation; wait receives the explanation comment');
  } finally {
    await close();
    if (running) await stopKemi(running);
  }
  // --live のExplanationの見方から: 更新バッジを押してもExplanationのまま読み直し、ページへのコメントのスレッドの
  // `Show on page` はPageの見方を出す（どちらも、直前のページ側の見方によらない）。
  root=await temporaryDirectory('kemi-explanation-live-badge-');
  state=await temporaryDirectory('kemi-explanation-live-badge-state-');
  try {
    await writeFile(join(root,'a.txt'),'old\n');
    await run('git',['init','-q',root]);await run('git',['-C',root,'add','a.txt']);
    await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
    await writeFile(join(root,'a.txt'),'new\n');
    const badgeSections=[{id:'badge',title:'Badge explanation',blocks:[{id:'intro',part:{type:'text',body:'Read while the code changes'},references:[]}]}];
    await writeFile(join(root,'badge-explanation.json'),JSON.stringify({sections:badgeSections}));
    running=await start(['--live',url,'--explanation',join(root,'badge-explanation.json')]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`document.body.dataset.reviewView==='explanation' && document.body.textContent.includes('Read while the code changes')`);
    // 起動直後のページ側の見方は Page だが、Explanation の上部バーは Code の見方を経た後と同じくレビューの題を出す。
    const topbarText=`Array.from(document.querySelectorAll('header.topbar *')).filter(e=>e.children.length===0&&e.checkVisibility()&&e.textContent.trim()).map(e=>e.textContent.trim()).join(' | ')`;
    const atStart=await evaluate(topbarText);
    assert.ok(atStart.includes(`Live review of ${url}`) && !atStart.includes('390px'),`the Explanation top bar shows the review title: ${atStart}`);
    await browser('find','role','button','click','--name','Code');
    await wait(`document.body.dataset.reviewView==='code'`);
    await browser('find','role','button','click','--name','Explanation','--exact');
    await wait(`document.body.dataset.reviewView==='explanation'`);
    assert.equal(await evaluate(topbarText),atStart,'the Explanation top bar is the same after the Code view');
    console.log('PASS: in --live the Explanation top bar shows the review title whichever view was shown before');
    await writeFile(join(root,'a.txt'),'newer\n');
    await wait(`document.querySelector('#update-badge')?.checkVisibility()`);
    await browser('find','role','button','click','--name','Update available','--exact');
    await wait(`!document.querySelector('#update-badge')?.checkVisibility()`);
    await frames();
    assert.equal(await evaluate(`document.body.dataset.reviewView`),'explanation','the update badge pressed in the Explanation view keeps the Explanation view');
    console.log('PASS: in --live the update badge pressed in the Explanation view refreshes without leaving the Explanation view');
    await postJson(running.url,'api/comment',{op:'add_page',page:{url:'/',width:1280,places:[{n:1,kind:'element',points:[],elements:[{selector:'h1',text:'/',rect:{x:0,y:0,w:300,h:40}}]}]},body:'On the page heading'});
    await browser('reload');
    await wait(`document.body.dataset.reviewView==='explanation' && document.body.textContent.includes('Read while the code changes')`);
    await browser('click','#cv-rail');
    await wait(`!!Array.from(document.querySelectorAll('#cv-items button')).find(e=>e.textContent.includes('On the page heading'))`);
    await evaluate(`Array.from(document.querySelectorAll('#cv-items button')).find(e=>e.textContent.includes('On the page heading')).click();true`);
    await wait(`!document.querySelector('#cv-thread').hidden`);
    // 付けた幅が今の表示幅と違えば、ボタンの名前は付けた幅（例 1280px）になる。どちらでも題は同じ。
    await evaluate(`Array.from(document.querySelectorAll('#cv-thread-head button')).find(e=>e.title==='Show / at 1280px').click();true`);
    await wait(`document.body.dataset.reviewView==='page'`,5000).catch(()=>{});
    assert.equal(await evaluate(`document.body.dataset.reviewView==='page' && document.querySelector('#live-stage').checkVisibility()`),true,`Show on page pressed from the Explanation view shows the Page view (${await evaluate(`document.body.dataset.reviewView`)})`);
    console.log('PASS: in --live Show on page on a page comment thread pressed from the Explanation view shows the Page view');
  } finally {
    await close();
    if (running) await stopKemi(running);
    await new Promise(resolve=>dev.close(resolve));
  }
}

if (runs('--range-navigation')) {
  root=await temporaryDirectory('kemi-explanation-range-');
  state=await temporaryDirectory('kemi-explanation-range-state-');
  await writeFile(join(root,'a.txt'),'old\n');await run('git',['init','-q',root]);await run('git',['-C',root,'add','a.txt']);
  const commit=()=>run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qam','fixture']);
  await commit();const base=(await run('git',['-C',root,'rev-parse','HEAD'])).stdout.trim();
  await writeFile(join(root,'a.txt'),'new\n');await commit();const sha=(await run('git',['-C',root,'rev-parse','HEAD'])).stdout.trim();
  const ref=unit=>({type:'code',unit,group_id:unit==='file'?'all':sha,path:'a.txt',side:'new',start_line:null,end_line:null});
  const refs=[ref('file'),ref('commit')];
  await writeFile(join(root,'explanation.json'),JSON.stringify({sections:[{id:'range',title:'Range overview',blocks:[{id:'entry',part:{type:'text',body:'Both group units'},references:refs}]}]}));
  for(const unit of ['file','commit']) try {
    running=await start(['--from',base,'--group-by',unit]);await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`document.querySelector('[aria-label="Review view"]')?.querySelector('[aria-pressed="true"]')?.textContent==='Code'`);
    assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).find(e=>e.textContent==='Explanation').disabled`),true);
    // 最終形の帯は、題の from...to が merge-base からの差分であることを文で添える。コミットごとには添えない。
    const note=`from the merge base of ${base} and HEAD`;
    await wait(`!!document.querySelector('#group-header .gh-line')`);
    assert.equal(await evaluate(`document.querySelector('#group-header').textContent.includes(${JSON.stringify(note)})`),unit==='file',`${unit}: the merge base note on the group band`);
    await stopKemi(running);
    running=await start(['--from',base,'--group-by',unit,'--explanation',join(root,'explanation.json')]);await browser('open',running.url);
    await wait(`document.body.textContent.includes('Both group units')`);
    assert.equal(await evaluate(`document.querySelector('[aria-label="Group unit"]').checkVisibility()`),false);
    const current=`Code a.txt (new) · ${unit==='file'?'Final state / all':`Per commit / ${sha}`}`;
    assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent===${JSON.stringify(current)})`),true);
    const other=unit==='file'?'commit':'file';
    const otherName=`Code a.txt (new) · ${other==='file'?'Final state / all':`Per commit / ${sha}`}`;
    await browser('find','role','button','click','--name',otherName,'--exact');
    await wait(`document.body.textContent.includes('Reference unavailable for this display version')`);
    await browser('find','role','button','click','--name','Close','--exact');
    await browser('set','viewport','390','900');
    assert.equal(await evaluate(`Array.from(document.querySelectorAll('button')).filter(e=>e.textContent.startsWith('Code a.txt')).every(e=>e.getBoundingClientRect().right<=innerWidth && e.getBoundingClientRect().left>=0)`),true);
    await browser('find','role','button','click','--name',current,'--exact');
    await wait(`document.querySelector('[aria-label="Group unit"]').checkVisibility()`);
    await browser('find','role','button','click','--name','Back to explanation');
    assert.equal(await evaluate(`document.querySelector('[aria-label="Group unit"]').checkVisibility()`),false);
    console.log(`PASS: range ${unit} starts on Code without explanation and Explanation with one, distinguishes reference group units, refuses an unloaded unit and returns without changing the reading revision`);
  } finally {
    await close();
    if (running) await stopKemi(running);
  }
}

if (runs('--code-links')) {
  // 作業ツリーのレビュー。説明の抜粋と、返信・発言の抜粋は、受け取った時点の行（保存した行）を出す。
  root=await temporaryDirectory('kemi-explanation-code-');
  state=await temporaryDirectory('kemi-explanation-code-state-');
  const source=Array.from({length:40},(_,i)=>`fn line_${i+1}() {}`);
  const changed=source.map((line,i)=>i===2||i===3?`fn changed_${i+1}() {}`:line);
  const write=lines=>writeFile(join(root,'src','a.rs'),`${lines.join('\n')}\n`);
  await mkdir(join(root,'src'));await write(source);
  await run('git',['init','-q',root]);await run('git',['-C',root,'add','src/a.rs']);
  await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
  await write(changed);
  const lineRef=(start,end)=>({type:'code',unit:null,group_id:'worktree',path:'src/a.rs',side:'new',start_line:start,end_line:end});
  const shortExcerpt={type:'excerpt',title:'Short excerpt',reference:lineRef(2,5)};
  const longExcerpt={type:'excerpt',title:'Long excerpt',reference:lineRef(10,29)};
  const sections=[{id:'code',title:'Code links',blocks:[
    {id:'intro',part:{type:'text',body:'Excerpts below.'},references:[]},
    {id:'short',part:shortExcerpt,references:[]},
    {id:'long',part:longExcerpt,references:[]},
    ...Array.from({length:6},(_,i)=>({id:`after-${i}`,part:{type:'text',body:`After paragraph ${i}\n\n${'Reader context. '.repeat(40)}`},references:[]})),
  ]}];
  await writeFile(join(root,'explanation.json'),JSON.stringify({sections}));
  const block=id=>`document.querySelector('[data-explanation-block="${id}"]')`;
  const rowsOf=host=>`Array.from(${host}?.querySelectorAll('.saved-line .saved-line-text')??[]).map(e=>e.textContent)`;
  const outdatedIn=host=>`!!${host}?.querySelector('.t-outdated-mark:not([hidden])')`;
  const updateCode=async()=>{
    await wait(`document.querySelector('#update-badge')?.checkVisibility()`);
    await browser('find','role','button','click','--name','Update available','--exact');
  };
  try {
    running=await start(['--worktree','--explanation',join(root,'explanation.json')]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`${rowsOf(block('short'))}.length===6`);
    // 新側の 2〜5 行は、変更の塊の中で消した 2 行を先に、足した 2 行を後に置いた 6 行。
    assert.deepEqual(await evaluate(rowsOf(block('short'))),['fn line_2() {}','fn line_3() {}','fn line_4() {}','fn changed_3() {}','fn changed_4() {}','fn line_5() {}']);
    assert.equal(await evaluate(`${block('short')}.querySelector('.line-reference-path').textContent`),'src/a.rs:2–5 (new)');
    // 20 行の抜粋は最初の 8 行と最後の 4 行、間に Show 8 more lines。押すと全部の行が出る。
    assert.equal(await evaluate(`${rowsOf(block('long'))}.length`),12);
    await evaluate(`(()=>{const more=Array.from(${block('long')}.querySelectorAll('button')).find(e=>e.textContent.includes('Show 8 more lines'));more.focus();more.click();return true;})()`);
    assert.equal(await evaluate(`${rowsOf(block('long'))}.length`),20);
    // 押したボタンは消えるので、フォーカスは body に落とさず、出した最初の行（9 行目）へ移す。
    assert.equal(await evaluate(`(()=>{const a=document.activeElement;return a!==document.body&&${block('long')}.contains(a)&&a.textContent.endsWith(${rowsOf(block('long'))}[8]);})()`),true,`focus moves to the first revealed row: ${await evaluate(`document.activeElement.outerHTML.slice(0,120)`)}`);
    assert.equal(await evaluate(`${outdatedIn(block('short'))} || ${outdatedIn(block('long'))}`),false);
    console.log('PASS: excerpts show the saved diff rows with the deleted lines first, and 20 rows fold to 12 with Show 8 more lines');
    // 抜粋の行は選べるが、選んでもコメントのボタンは出さない。コメントは見出しの行のボタンから、ブロック全体に付ける。
    // 行は言語の色付けで語ごとの要素に分かれるので、最初の文字のノードの中で選ぶ。
    await selectText(`document.createTreeWalker(${block('short')}.querySelector('.saved-line-text'),NodeFilter.SHOW_TEXT).nextNode()`,0,2);
    assert.equal(await evaluate(`getSelection().toString()`),'fn');
    assert.equal(await evaluate(`!!document.querySelector('.explanation-selection-comment')?.checkVisibility()`),false);
    await evaluate(`getSelection().removeAllRanges();true`);
    await browser('find','role','button','click','--name','Comment on Short excerpt','--exact');
    await wait(`document.querySelector('.explanation-comment-editor')?.checkVisibility()`);
    assert.equal(await evaluate(`document.querySelector('.explanation-comment-quote').textContent`),'Short excerpt');
    assert.ok(await evaluate(`document.querySelector('.explanation-comment-target').textContent.includes('Whole block')`));
    await evaluate(`(()=>{const input=document.querySelector('.explanation-comment-editor textarea');input.value='Why these lines?';input.dispatchEvent(new Event('input'));return true})()`);
    await browser('find','role','button','click','--name','Add comment','--exact');
    await wait(`${block('short')}.querySelector(':scope > .explanation-cards')?.textContent.includes('Why these lines?')`);
    console.log('PASS: excerpt lines can be selected without a selection comment button, and the heading button comments on the whole block quoting its title');
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    const cli=(...args)=>kemiOutput(binary,args,{cwd:root,env:isolatedEnvironment(state)});
    const comment=(await getJson(running.url,'api/review')).comments.find(c=>c.body==='Why these lines?');
    const replyExcerpt={type:'excerpt',title:'Reply excerpt',reference:lineRef(3,4)};
    const messageExcerpt={type:'excerpt',title:'Message excerpt',reference:lineRef(6,7)};
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[
      {type:'reply',comment_id:comment.id,parts:[{type:'text',body:'Because of this.'},replyExcerpt]},
      {type:'message',parts:[messageExcerpt]},
    ]})});
    await evaluate(`${block('short')}.querySelector('.explanation-card').click();true`);
    const thread=`document.querySelector('#cv-thread-body')`;
    await wait(`${rowsOf(`${thread}.querySelector('.part-excerpt')`)}.length===6`);
    // スレッドの引用は元のブロックの抜粋、返信は返信の抜粋（新側の 3〜4 行は足した 2 行。消した行は範囲の最初の行より前）。
    assert.deepEqual(await evaluate(`Array.from(${thread}.querySelectorAll('.part-excerpt')).map(e=>e.querySelector('.line-reference-path').textContent)`),['src/a.rs:2–5 (new)','src/a.rs:3–4 (new)']);
    assert.deepEqual(await evaluate(rowsOf(`${thread}.querySelectorAll('.part-excerpt')[1]`)),['fn changed_3() {}','fn changed_4() {}']);
    // 返信の抜粋を Show N more lines で開いた後に別の返信が届き、スレッドを描き直しても、抜粋は開いたまま。
    const foldedReply={type:'excerpt',title:'Folded reply excerpt',reference:lineRef(11,30)};
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'reply',comment_id:comment.id,parts:[foldedReply]}]})});
    const folded=`Array.from(${thread}.querySelectorAll('.part-excerpt')).find(e=>e.textContent.includes('Folded reply excerpt'))`;
    await wait(`${rowsOf(folded)}.length===12`);
    await evaluate(`(()=>{const e=${folded};window.__kemiUnfolded=e;Array.from(e.querySelectorAll('button')).find(b=>b.textContent.includes('Show 8 more lines')).click();return true})()`);
    assert.equal((await evaluate(rowsOf(folded))).length,20);
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'reply',comment_id:comment.id,body:'Redraw after unfolding.'}]})});
    await wait(`!window.__kemiUnfolded.isConnected && ${thread}.textContent.includes('Redraw after unfolding.')`);
    assert.deepEqual({rows:(await evaluate(rowsOf(folded))).length,more:await evaluate(`!!${folded}.querySelector('.saved-lines-more')`)},{rows:20,more:false},'the unfolded reply excerpt stays unfolded after the thread is redrawn');
    console.log('PASS: a reply excerpt opened with Show N more lines stays open when another reply redraws the thread');
    await browser('find','role','button','click','--name','‹ Conversation');
    const list=`document.querySelector('#cv-list')`;
    const message=`Array.from(${list}.querySelectorAll('.part-excerpt')).find(e=>e.textContent.includes('Message excerpt'))`;
    await wait(`${rowsOf(message)}.length===2`);
    assert.deepEqual(await evaluate(rowsOf(message)),['fn line_6() {}','fn line_7() {}']);
    console.log('PASS: the thread quotes the excerpt with its saved lines, and replies and messages show their own excerpts');
    // 指した範囲の前に行を足して取り込み直すと、行はそのままで Outdated が付く。元に戻して取り込み直すと消える。
    await write(['// inserted',...changed]);
    await updateCode();
    await wait(`${outdatedIn(block('short'))} && ${outdatedIn(block('long'))} && ${outdatedIn(message)}`);
    assert.deepEqual(await evaluate(rowsOf(block('short'))),['fn line_2() {}','fn line_3() {}','fn line_4() {}','fn changed_3() {}','fn changed_4() {}','fn line_5() {}']);
    assert.deepEqual(await evaluate(rowsOf(message)),['fn line_6() {}','fn line_7() {}']);
    await write(changed);
    await updateCode();
    await wait(`!${outdatedIn(block('short'))} && !${outdatedIn(block('long'))} && !${outdatedIn(message)}`);
    console.log('PASS: after inserting a line before the range and updating, explanation and message excerpts keep their saved rows with Outdated, and reverting removes it');
    // Open in Code は Code の見方のその行へ移り、Back to explanation で元の読み位置へ戻る。
    await evaluate(`${block('long')}.scrollIntoView({block:'start'});true`);
    await frames();
    const readingTop=await evaluate(`document.querySelector('[aria-label="Explanation"][role="region"]').scrollTop`);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:10–29 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_10() {}'))`);
    // 押したボタンは隠れた本文の中にあるので、フォーカスは Back to explanation へ移る。
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Back to explanation'},'focus moves from the hidden excerpt button to Back to explanation');
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation'`);
    await frames();
    assert.equal(await evaluate(`document.querySelector('[aria-label="Explanation"][role="region"]').scrollTop`),readingTop);
    console.log('PASS: Open in Code moves to the line in the Code view and Back to explanation restores the reading position');
    // 狭い画面では、会話パネルのシートの中の抜粋から移ると、シートを閉じて移った先の行を見せる。
    await browser('set','viewport','390','900');
    await evaluate(`${block('short')}.querySelector('.explanation-card').click();true`);
    await wait(`document.querySelector('#conversation').dataset.open==='true' && ${rowsOf(`${thread}.querySelectorAll('.part-excerpt')[1]`)}.length===2`);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:3–4 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && document.querySelector('#conversation').dataset.open==='false'`);
    await wait(`(()=>{const row=Array.from(document.querySelectorAll('[data-kemi-row]')).find(e=>e.textContent.includes('fn changed_3() {}'));const box=row?.getBoundingClientRect();return !!box && box.top>=0 && box.bottom<=innerHeight && document.elementFromPoint(innerWidth/2,(box.top+box.bottom)/2)?.closest('[data-kemi-row]')===row})()`);
    // 押したボタンは閉じたシートと一緒に隠れるので、フォーカスは Back to explanation へ移る。
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Back to explanation'},'at 390px focus moves from the closed sheet to Back to explanation');
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation'`);
    await browser('set','viewport','1280','900');
    console.log('PASS: at 390px Open in Code from an excerpt in the Conversation sheet closes the sheet and shows the line');
    // 版 1 の抜粋にコメントした後、コードを変えて同じ抜粋の版 2 を受け取る。本文は版 2 の行、引用は版 1 の行。
    const edited=changed.map((line,i)=>i===4?'fn edited_5() {}':line);
    await write(edited);
    await updateCode();
    await wait(`${outdatedIn(block('short'))}`);
    const current=JSON.parse(await cli('explain',id,'--context'));
    await writeFile(join(root,'update.json'),JSON.stringify({expected_revision:current.explanation_revision,base_display_version:current.diff_display_version,sections}));
    await cli('explain',id,'--file',join(root,'update.json'));
    await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision 2'))`);
    await browser('find','role','button','click','--name','Open explanation revision 2');
    await wait(`${rowsOf(block('short'))}.includes('fn edited_5() {}')`);
    assert.equal(await evaluate(outdatedIn(block('short'))),false);
    await evaluate(`${block('short')}.querySelector('.explanation-card').click();true`);
    await wait(`${rowsOf(`${thread}.querySelector('.part-excerpt')`)}.length===6`);
    assert.deepEqual(await evaluate(rowsOf(`${thread}.querySelector('.part-excerpt')`)),['fn line_2() {}','fn line_3() {}','fn line_4() {}','fn changed_3() {}','fn changed_4() {}','fn line_5() {}']);
    console.log('PASS: revision 2 shows the lines read at revision 2 while the thread quote keeps the revision 1 lines');
    // 保留して復元しても同じ行が出る。
    await stopKemi(running);
    running=await start(['--resume',id]);await browser('open',running.url);
    await wait(`${rowsOf(block('short'))}.length===7`);
    assert.deepEqual(await evaluate(rowsOf(block('short'))),['fn line_2() {}','fn line_3() {}','fn line_4() {}','fn line_5() {}','fn changed_3() {}','fn changed_4() {}','fn edited_5() {}']);
    await browser('find','role','button','click','--name','‹ Conversation').catch(()=>{});
    await evaluate(`${block('short')}.querySelector('.explanation-card').click();true`);
    await wait(`Array.from(${thread}.querySelectorAll('.part-excerpt')).length===3`);
    assert.deepEqual(await evaluate(rowsOf(`${thread}.querySelectorAll('.part-excerpt')[1]`)),['fn changed_3() {}','fn changed_4() {}']);
    // 開いた抜粋はページを開いている間だけ覚えるので、復元したページでは畳んで出す。
    assert.equal((await evaluate(rowsOf(folded))).length,12,'the reply excerpt opened before suspending is folded again after resuming');
    console.log('PASS: suspended and resumed excerpts show the same saved lines in the explanation and the conversation');
    // スレッドの引用の抜粋も、開いた後に発言が届いて描き直しても開いたまま。
    await browser('find','role','button','click','--name','Comment on Long excerpt','--exact');
    await wait(`document.querySelector('.explanation-comment-editor')?.checkVisibility()`);
    await evaluate(`(()=>{const input=document.querySelector('.explanation-comment-editor textarea');input.value='Why so long?';input.dispatchEvent(new Event('input'));return true})()`);
    await browser('find','role','button','click','--name','Add comment','--exact');
    await wait(`${block('long')}.querySelector(':scope > .explanation-cards')?.textContent.includes('Why so long?')`);
    await evaluate(`${block('long')}.querySelector('.explanation-card').click();true`);
    const quoted=`${thread}.querySelector('.cv-context .part-excerpt')`;
    await wait(`${thread}.textContent.includes('Why so long?') && ${rowsOf(quoted)}.length===12`);
    await evaluate(`(()=>{const e=${quoted};window.__kemiQuoted=e;Array.from(e.querySelectorAll('button')).find(b=>b.textContent.includes('Show 8 more lines')).click();return true})()`);
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'message',body:'Redraw the quote.'}]})});
    await wait(`!window.__kemiQuoted.isConnected && !!${quoted}`);
    assert.deepEqual({rows:(await evaluate(rowsOf(quoted))).length,more:await evaluate(`!!${quoted}.querySelector('.saved-lines-more')`)},{rows:20,more:false},'the unfolded quote excerpt stays unfolded after the thread is redrawn');
    console.log('PASS: the thread quote excerpt opened with Show N more lines stays open when a message redraws the thread');
  } finally {
    await close();
    if (running) await stopKemi(running);
  }
  // --live のレビュー。返信と発言の抜粋が出て、同じ手順で Outdated が付いて消える。
  root=await temporaryDirectory('kemi-explanation-code-live-');
  state=await temporaryDirectory('kemi-explanation-code-live-state-');
  const dev=createServer((_,res)=>{res.setHeader('Content-Type','text/html');res.end('<html><body><h1>Live page</h1></body></html>')});
  await new Promise(resolve=>dev.listen(0,'127.0.0.1',resolve));
  try {
    await mkdir(join(root,'src'));await write(source);
    await run('git',['init','-q',root]);await run('git',['-C',root,'add','src/a.rs']);
    await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
    await write(changed);
    running=await start(['--live',`http://127.0.0.1:${dev.address().port}/`]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`document.querySelector('#live-stage')?.checkVisibility()`);
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    const file=(await getJson(running.url,'api/review')).groups[0].files[0];
    const question=await postJson(running.url,'api/comment',{op:'add',file_id:file.id,side:'new',body:'Live question'});
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[
      {type:'message',parts:[{type:'text',body:'Live excerpt'},{type:'excerpt',title:'Live excerpt',reference:lineRef(2,5)}]},
      {type:'reply',comment_id:question.id,parts:[{type:'text',body:'Live answer'},{type:'excerpt',title:'Live reply excerpt',reference:lineRef(6,7)}]},
    ]})});
    const live=`Array.from(document.querySelectorAll('.part-excerpt')).find(e=>e.textContent.includes('Live excerpt'))`;
    const liveReply=`Array.from(document.querySelectorAll('.part-excerpt')).find(e=>e.textContent.includes('Live reply excerpt'))`;
    // API で足したコメントは、読み込み直した画面の一覧に載る。
    await browser('reload');
    await wait(`document.querySelector('#live-stage')?.checkVisibility()`);
    await evaluate(`document.querySelector('button[aria-label^="Conversation ("]').click();true`);
    await wait(`${rowsOf(live)}.length===6`);
    await wait(`Array.from(document.querySelectorAll('#cv-list .cv-last')).some(e=>e.textContent.includes('Live answer'))`);
    await evaluate(`Array.from(document.querySelectorAll('#cv-list .cv-last')).find(e=>e.textContent.includes('Live answer')).click();true`);
    await wait(`${rowsOf(liveReply)}.length===2`);
    assert.equal(await evaluate(`${outdatedIn(liveReply)}`),false);
    await write(['// inserted',...changed]);
    await updateCode();
    await wait(outdatedIn(liveReply));
    await write(changed);
    await updateCode();
    await wait(`!${outdatedIn(liveReply)}`);
    // 読んでいる説明の無い返信からも Open in Code で Code の見方へ移れる。説明から移っていないので戻る操作は出ない。
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:6–7 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_6() {}'))`);
    assert.equal(await evaluate(`document.querySelector('[aria-label="Back to explanation"]')?.checkVisibility() ?? false`),false);
    // 押したボタンは Conversation の中に残るので、フォーカスはそのまま。
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Open in Code: src/a.rs:6–7 (new)'},'focus stays on the excerpt button in the Conversation');
    await browser('find','role','button','click','--name','‹ Conversation').catch(()=>{});
    await wait(`${rowsOf(live)}.length===6`);
    assert.equal(await evaluate(outdatedIn(live)),false);
    await write(['// inserted',...changed]);
    await updateCode();
    await wait(outdatedIn(live));
    await write(changed);
    await updateCode();
    await wait(`!${outdatedIn(live)}`);
    // 範囲がいまの行数を超えると、Outdated に加えて理由を出し、Open in Code を使えなくする。
    await write(changed.slice(0,3));
    await updateCode();
    await wait(`${live}?.querySelector('.line-reference-unavailable:not([hidden])')?.textContent==='Reference unavailable for this display version · The requested lines are no longer present.'`);
    assert.equal(await evaluate(`${outdatedIn(live)} && ${live}.querySelector('.line-reference-open').disabled`),true);
    console.log('PASS: --live replies and messages show excerpts that become Outdated after an inserted line and clear after reverting; a reply excerpt opens Code without an explanation; a range past the end gives the reason and disables Open in Code');
  } finally {
    await close();
    if (running) await stopKemi(running);
    dev.close();
  }
}

if (runs('--code-panel')) {
  // 図の要素の参照。参照を持つ要素に ‹› が付き、押すと説明の横の列にコードの面が開く。
  root=await temporaryDirectory('kemi-explanation-panel-');
  state=await temporaryDirectory('kemi-explanation-panel-state-');
  const source=Array.from({length:40},(_,i)=>`fn line_${i+1}() {}`);
  const changed=source.map((line,i)=>i===2||i===3?`fn changed_${i+1}() {}`:line);
  const write=lines=>writeFile(join(root,'src','a.rs'),`${lines.join('\n')}\n`);
  await mkdir(join(root,'src'));await write(source);
  await run('git',['init','-q',root]);await run('git',['-C',root,'add','src/a.rs']);
  await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
  await write(changed);
  const lineRef=(start,end)=>({type:'code',unit:null,group_id:'worktree',path:'src/a.rs',side:'new',start_line:start,end_line:end});
  const panelSequence={type:'sequence',title:'Panel sequence',role:'example',participants:[{id:'r',label:'Reader'},{id:'s',label:'Server'}],
    events:[{type:'message',id:'ask',from:'r',to:'s',label:'Ask',kind:'call'},{type:'message',from:'s',to:'r',label:'Plain',kind:'return'},
      {type:'loop',condition:'again',messages:[{type:'message',id:'retry',from:'r',to:'s',label:'Retry',kind:'call'}]},
      {type:'message',id:'done',from:'s',to:'r',label:'Done',kind:'return'}],
    element_references:{ask:[lineRef(2,5),lineRef(10,12)],retry:[lineRef(6,7)],done:[lineRef(20,22)]}};
  const panelFlow={type:'flow',title:'Panel flow',role:'example',nodes:[{id:'a',kind:'process',label:'Start here'},{id:'b',kind:'process',label:'No code'},{id:'c',kind:'process',label:'Finish'}],
    edges:[{from:'a',to:'b'},{from:'b',to:'c'}],element_references:{a:[lineRef(2,3)],c:[lineRef(30,31)]}};
  const longLabel='長いラベル'.repeat(12);
  const panelGrid={type:'diagram',title:'Panel grid',role:'example',source:`| x | y | z |\nx = ${longLabel}\ny = Plain node\nz = Last node\nx -> y\ny -> z`,
    element_references:{x:[lineRef(8,9)],z:[lineRef(14,15)]}};
  // 送り手・受け手・メッセージの長いラベルを並べた見出しは、幅 390px の面の高さを超える。
  const tallLabels={from:'Sender label '.repeat(30).trim(),to:'Receiver label '.repeat(25).trim(),message:'Message label '.repeat(30).trim()};
  const tallSequence={type:'sequence',title:'Tall heading',role:'example',participants:[{id:'f',label:tallLabels.from},{id:'t',label:tallLabels.to}],
    events:[{type:'message',id:'long',from:'f',to:'t',label:tallLabels.message,kind:'call'},{type:'message',id:'short',from:'t',to:'f',label:'Short',kind:'return'}],
    element_references:{long:[lineRef(16,17),lineRef(18,19)],short:[lineRef(20,21)]}};
  const sections=[{id:'panel',title:'Panel',blocks:[
    {id:'intro',part:{type:'text',body:`Intro\n\n${'Reader context before the diagrams. '.repeat(30)}`},references:[]},
    {id:'seq',part:panelSequence,references:[]},
    {id:'flow',part:panelFlow,references:[]},
    {id:'grid',part:panelGrid,references:[]},
    ...Array.from({length:6},(_,i)=>({id:`after-${i}`,part:{type:'text',body:`After paragraph ${i}\n\n${'Reader context. '.repeat(40)}`},references:[]})),
    {id:'tall',part:tallSequence,references:[]},
  ]}];
  await writeFile(join(root,'explanation.json'),JSON.stringify({sections}));
  const block=id=>`document.querySelector('[data-explanation-block="${id}"]')`;
  const link=(blockId,id)=>`${block(blockId)}?.querySelector('[data-element-id="${id}"]')`;
  const panelShown=`(!document.querySelector('#code-panel').hidden && document.querySelector('#code-panel').checkVisibility())`;
  const conversationShown=`document.querySelector('#conversation .cv-panel').checkVisibility()`;
  const panelGone=`document.querySelector('#code-panel').hidden && !document.querySelector('#rail-code').checkVisibility()`;
  const panelState=`({from:document.querySelector('#cp-from').textContent,name:document.querySelector('#cp-name').textContent,pos:document.querySelector('#cp-pos').textContent,prev:document.querySelector('#cp-prev').disabled,next:document.querySelector('#cp-next').disabled,paths:Array.from(document.querySelectorAll('#cp-cards .line-reference-path')).map(e=>e.textContent)})`;
  const scroller=`document.querySelector('[aria-label="Explanation"][role="region"]')`;
  // 面の幅は、右の列の左の縁からタブの列までの幅。
  const panelWidth=`Math.round(document.querySelector('#conversation').getBoundingClientRect().width-document.querySelector('.cv-rail-col').getBoundingClientRect().width)`;
  const pressAt=async selector=>{
    await evaluate(`${selector}.scrollIntoView({block:'center'});true`);await frames();
    const box=await evaluate(`(()=>{const r=${selector}.getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);
    await browser('mouse','move',String(box.x),String(box.y));await browser('mouse','down');await browser('mouse','up');
  };
  const updateCode=async()=>{
    await wait(`document.querySelector('#update-badge')?.checkVisibility()`);
    await browser('find','role','button','click','--name','Update available','--exact');
  };
  const seenFiles=async()=>(await getJson(running.url,'api/review')).groups.flatMap(g=>g.files).filter(f=>f.seen).map(f=>f.path);
  const centerOf=async selector=>evaluate(`(()=>{const r=${selector}.getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);
  const dialogLink=id=>`document.querySelector('dialog [data-element-id="${id}"]')`;
  /** 図が、それをスクロールさせる枠の中に見えているか。狭い画面では、図の 100px 以上が下からのシートより上に見えているか。 */
  const inView=selector=>`(()=>{const e=${selector};const r=e.getBoundingClientRect();let s=e.parentElement;while(s&&!(['auto','scroll'].includes(getComputedStyle(s).overflowY)&&s.scrollHeight>s.clientHeight))s=s.parentElement;const f=s?s.getBoundingClientRect():{top:0,bottom:innerHeight};if(innerWidth<720)return Math.min(r.bottom,document.querySelector('#conversation').getBoundingClientRect().top)-Math.max(r.top,f.top)>=100;return r.height>0&&r.top>=f.top-1&&r.bottom<=f.bottom+1})()`;
  /**
   * 図を別表示で開き、中で要素を押す。ドラッグは図を動かすだけで面を開かない。参照を持つ要素をマウスで押すと、
   * 別表示が閉じ、インラインの同じ要素を押したときと同じ面が開く。もう一度別表示を開き、Enter でも同じように開く。
   * @param {string} diagram 図の .part-diagram を読む式
   * @param {(id: string) => string} inline インラインの要素を読む式
   * @param {{ids: string[], labels: string[], first: {id: string, state: object, rows?: string[]}, second: {id: string, name: string}, visible?: boolean}} expected
   *   labels は別表示の中の message のラベル（参照を持つものに ‹›、参照が 2 個なら ‹›²）
   */
  const pressInSeparateView=async (diagram,inline,{ids,labels,first,second,visible=true})=>{
    const view=await evaluate(`document.body.dataset.reviewView`);
    const openSeparately=async()=>{
      await evaluate(`${diagram}.querySelector('button[aria-label="Open diagram separately"]').click();true`);
      await wait(`!!document.querySelector('dialog text[data-message-label]')`);
    };
    const opened=async name=>{
      await wait(`!document.querySelector('dialog') && ${panelShown}`);
      await frames();
      assert.equal(await evaluate(`document.body.dataset.reviewView`),view,`${name}: the view stays`);
      assert.equal(await evaluate(`document.activeElement?.id`),'cp-title',`${name}: focus is on the panel heading as for an inline keyboard press`);
    };
    await openSeparately();
    assert.deepEqual(await evaluate(`Array.from(document.querySelectorAll('dialog .diagram-link')).map(e=>e.dataset.elementId)`),ids,'only referenced elements are pressable in the separate view');
    assert.deepEqual(await evaluate(`Array.from(document.querySelectorAll('dialog text[data-message-label]')).map(e=>e.textContent)`),labels,'the separate view draws the marks on the labels');
    const transform=()=>evaluate(`document.querySelector('dialog .part-diagram-surface svg').style.transform`);
    const before=await transform();
    const start=await centerOf(dialogLink(first.id));
    await browser('mouse','move',String(start.x),String(start.y));await browser('mouse','down');
    await browser('mouse','move',String(start.x+40),String(start.y+10));await browser('mouse','up');
    await frames();
    assert.notEqual(await transform(),before,'the drag moves the separate diagram');
    assert.equal(await evaluate(`!!document.querySelector('dialog')`),true,'the drag keeps the separate view open');
    assert.equal(await evaluate(panelShown),false,'the drag does not open the panel');
    // 参照のない要素は、押しても何も開かず、別表示も閉じない。
    const plain=await centerOf(`Array.from(document.querySelectorAll('dialog text[data-message-label]')).find(e=>e.textContent==='Plain')`);
    await browser('mouse','move',String(plain.x),String(plain.y));await browser('mouse','down');await browser('mouse','up');
    await frames();
    assert.equal(await evaluate(`!!document.querySelector('dialog')`),true,'a press on an element without references keeps the separate view open');
    assert.equal(await evaluate(panelShown),false,'a press on an element without references opens nothing');
    const box=await centerOf(dialogLink(first.id));
    await browser('mouse','move',String(box.x),String(box.y));await browser('mouse','down');await browser('mouse','up');
    await opened('mouse');
    assert.deepEqual(await evaluate(panelState),first.state);
    if (first.rows) assert.deepEqual(await evaluate(`Array.from(document.querySelectorAll('#cp-cards .saved-line-text')).map(e=>e.textContent)`),first.rows);
    if (visible) assert.ok(await evaluate(`${inline(first.id)}.classList.contains('current')`));
    if (visible) assert.equal(await evaluate(inView(`${inline(first.id)}.closest('.part-diagram-surface')`)),true,'the diagram of the pressed element is visible beside the panel');
    await browser('press','Escape');await wait(`!${panelShown}`);
    await openSeparately();
    await evaluate(`${dialogLink(second.id)}.focus();true`);
    await browser('press','Enter');
    await opened('keyboard');
    assert.equal((await evaluate(panelState)).name,second.name);
    if (visible) assert.equal(await evaluate(inView(`${inline(second.id)}.closest('.part-diagram-surface')`)),true,'the diagram of the element pressed with Enter is visible beside the panel');
    await browser('press','Escape');await wait(`!${panelShown}`);
  };
  try {
    running=await start(['--worktree','--explanation',join(root,'explanation.json')]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`!!${link('seq','ask')} && !!${link('flow','a')} && !!${link('grid','x')}`);
    // 参照を持つ要素だけに印が付き、参照が 2 個の要素は ‹›²。図の見出しの行に ‹› opens code。
    assert.deepEqual(await evaluate(`Array.from(${block('seq')}.querySelectorAll('text[data-message-label]')).map(e=>e.textContent)`),['Ask ‹›²','Plain','Retry ‹›','Done ‹›']);
    assert.deepEqual(await evaluate(`Array.from(${block('seq')}.querySelectorAll('.diagram-link')).map(e=>e.dataset.elementId)`),['ask','retry','done']);
    assert.deepEqual(await evaluate(`Array.from(${block('flow')}.querySelectorAll('[data-node-label]')).map(e=>e.textContent)`),['Start here ‹›','No code','Finish ‹›']);
    assert.deepEqual(await evaluate(`Array.from(${block('flow')}.querySelectorAll('.diagram-link')).map(e=>e.dataset.elementId)`),['a','c']);
    assert.deepEqual(await evaluate(`Array.from(${block('grid')}.querySelectorAll('.diagram-link')).map(e=>e.dataset.elementId)`),['x','z']);
    assert.ok(await evaluate(`${block('grid')}.querySelector('[data-element-id="x"]').textContent.endsWith('… ‹›')`));
    assert.ok(await evaluate(`Array.from(${block('grid')}.querySelectorAll('svg g')).some(g=>g.textContent==='Plain node' && !g.matches('.diagram-link') && !g.hasAttribute('tabindex'))`));
    assert.deepEqual(await evaluate(`['seq','flow','grid'].map(id=>document.querySelector('[data-explanation-block="'+id+'"] .part-diagram-hint')?.textContent)`),['‹› opens code','‹› opens code','‹› opens code']);
    console.log('PASS: only referenced elements carry ‹› (with ² for two references) and diagrams with them show ‹› opens code');
    // 参照のない要素は押しても何も開かない。
    const plain=`Array.from(${block('seq')}.querySelectorAll('text[data-message-label]')).find(e=>e.textContent==='Plain')`;
    await pressAt(plain);await frames();
    assert.equal(await evaluate(panelShown),false);
    // 図の上のドラッグは図を動かし、押した要素を開かない。
    await evaluate(`${link('seq','ask')}.scrollIntoView({block:'center'});true`);await frames();
    const askBox=await evaluate(`(()=>{const r=${link('seq','ask')}.getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);
    const transform=()=>evaluate(`${block('seq')}.querySelector('.part-diagram-surface svg').style.transform`);
    const beforeDrag=await transform();
    await browser('mouse','move',String(askBox.x),String(askBox.y));await browser('mouse','down');
    await browser('mouse','move',String(askBox.x+40),String(askBox.y+10));await browser('mouse','up');
    await frames();
    assert.notEqual(await transform(),beforeDrag);
    assert.equal(await evaluate(panelShown),false);
    console.log('PASS: elements without references do not open the panel, and dragging over a referenced element moves the diagram without opening it');
    // マウスで開く。読み位置と Seen は変わらず、会話パネルは出ない。
    const seenBefore=await seenFiles();
    await evaluate(`${link('seq','ask')}.scrollIntoView({block:'center'});true`);await frames();
    const topBefore=await evaluate(`${link('seq','ask')}.getBoundingClientRect().top`);
    await pressAt(link('seq','ask'));
    await wait(panelShown);
    const seqTop=await evaluate(`${link('seq','ask')}.getBoundingClientRect().top`);
    assert.deepEqual(await evaluate(panelState),{from:'SEQUENCE · Panel sequence',name:'Reader → Server: Ask',pos:'1 / 3',prev:true,next:false,paths:['src/a.rs:2–5 (new)','src/a.rs:10–12 (new)']});
    assert.deepEqual(await evaluate(`Array.from(document.querySelectorAll('#cp-cards .cp-card')[0].querySelectorAll('.saved-line-text')).map(e=>e.textContent)`),['fn line_2() {}','fn line_3() {}','fn line_4() {}','fn changed_3() {}','fn changed_4() {}','fn line_5() {}']);
    assert.equal(await evaluate(`document.body.dataset.reviewView`),'explanation');
    assert.equal(await evaluate(conversationShown),false);
    assert.ok(await evaluate(`${link('seq','ask')}.classList.contains('current')`));
    assert.ok(Math.abs(seqTop-(await evaluate(`${link('seq','ask')}.getBoundingClientRect().top`)))<1);
    assert.deepEqual(await seenFiles(),seenBefore);
    assert.equal(await evaluate(panelWidth),420);
    console.log('PASS: a mouse press opens the code panel beside the explanation at 420px with the kind, title, label, position and saved rows, without changing the view or Seen');
    // 境界が伝える幅は、いま出ている面の幅。窓が狭くて覚えた幅より狭く出ているときも同じ。
    const separatorValue=`(()=>{const e=document.querySelector('[role="separator"][aria-label="Code panel width"]');return {now:Number(e.getAttribute('aria-valuenow')),min:Number(e.getAttribute('aria-valuemin')),max:Number(e.getAttribute('aria-valuemax'))}})()`;
    const separatorAt={};
    for (const width of ['1280','800']) {
      await browser('set','viewport',width,'900');await frames();await frames();
      separatorAt[width]={shown:await evaluate(panelWidth),value:await evaluate(separatorValue)};
    }
    await browser('set','viewport','1280','900');await frames();
    assert.ok(separatorAt['800'].shown<separatorAt['1280'].shown,`the 800px window shows the panel narrower than its remembered width (${JSON.stringify(separatorAt)})`);
    for (const [width,{shown,value}] of Object.entries(separatorAt)) {
      assert.equal(value.now,shown,`${width}px: the separator reports the shown width`);
      assert.ok(value.min>0 && value.min<=value.now && value.now<=value.max,`${width}px: the shown width is within the separator range (${JSON.stringify(value)})`);
    }
    // Prev / Next は同じ図の参照を持つ要素を書いた順に移り、端ではその向きを使えない。
    await browser('find','role','button','click','--name','Next ›');
    assert.deepEqual(await evaluate(panelState),{from:'SEQUENCE · Panel sequence',name:'Reader → Server: Retry',pos:'2 / 3',prev:false,next:false,paths:['src/a.rs:6–7 (new)']});
    await browser('find','role','button','click','--name','Next ›');
    assert.deepEqual(await evaluate(panelState),{from:'SEQUENCE · Panel sequence',name:'Server → Reader: Done',pos:'3 / 3',prev:false,next:true,paths:['src/a.rs:20–22 (new)']});
    assert.ok(await evaluate(`${link('seq','done')}.classList.contains('current') && !${link('seq','ask')}.classList.contains('current')`));
    await browser('find','role','button','click','--name','‹ Prev');
    assert.equal((await evaluate(panelState)).pos,'2 / 3');
    console.log('PASS: Prev and Next move through the referenced messages in event order, including inside a loop, and are unavailable at the ends');
    // 面を開いたまま図を別表示にすると、Esc は一番上の別表示だけを閉じ、下の面は残す。
    // 別表示の中でフォーカスしていた要素が、拡大率の変化での図の描き直しで消え、フォーカスが body に落ちたときも同じ。
    const scrolled=await evaluate(`${scroller}.scrollTop`);
    for (const focusOnBody of [false,true]) {
      await evaluate(`${block('flow')}.querySelector('button[aria-label="Open diagram separately"]').click();true`);
      await wait(`!!document.querySelector('dialog[open]')`);
      if (focusOnBody) {
        await evaluate(`document.querySelector('dialog [data-element-id]').focus();document.body.style.zoom='1.1';true`);
        await wait(`document.activeElement===document.body`);
      }
      await browser('press','Escape');
      await wait(`!document.querySelector('dialog')`);
      await frames();
      assert.equal(await evaluate(panelShown),true,`Esc closes only the separate view and keeps the code panel (focus on body: ${focusOnBody})`);
      if (focusOnBody) {
        await evaluate(`document.body.style.zoom='';true`);await frames();
      }
    }
    await evaluate(`${scroller}.scrollTop=${scrolled};true`);await frames();
    // Esc で閉じると、要素の高さはそのままで、会話パネルは開く前の畳んだ状態に戻る。
    await browser('press','Escape');
    await wait(`!${panelShown}`);
    assert.equal(await evaluate(conversationShown),false);
    assert.ok(Math.abs(topBefore-(await evaluate(`${link('seq','ask')}.getBoundingClientRect().top`)))<1);
    assert.equal(await evaluate(`document.querySelector('#code-panel').hidden && !document.querySelector('#rail-code').checkVisibility()`),true);
    // flow はキーボードで開く。Tab で要素へ移り、Enter で開く。次の要素へ Tab で移り、Space で開く。
    await evaluate(`${block('flow')}.querySelector('.part-diagram-surface').focus();true`);
    await browser('press','Tab');
    assert.equal(await evaluate(`document.activeElement?.dataset.elementId`),'a');
    await browser('press','Enter');
    await wait(panelShown);
    assert.deepEqual(await evaluate(panelState),{from:'FLOW · Panel flow',name:'Start here',pos:'1 / 2',prev:true,next:false,paths:['src/a.rs:2–3 (new)']});
    await browser('press','Escape');await wait(`!${panelShown}`);
    assert.equal(await evaluate(`document.activeElement?.dataset.elementId`),'a');
    await browser('press','Tab');
    assert.equal(await evaluate(`document.activeElement?.dataset.elementId`),'c');
    await browser('press',' ');
    await wait(panelShown);
    assert.equal((await evaluate(panelState)).name,'Finish');
    // grid の長いラベルの node は、押すと全文の開閉ではなく面を開き、見出しに全文を出す。
    await pressAt(link('grid','x'));
    await wait(`document.querySelector('#cp-name').textContent===${JSON.stringify(longLabel)}`);
    assert.deepEqual(await evaluate(panelState),{from:'DIAGRAM · Panel grid',name:longLabel,pos:'1 / 2',prev:true,next:false,paths:['src/a.rs:8–9 (new)']});
    assert.equal(await evaluate(`${link('grid','x')}.hasAttribute('aria-expanded')`),false);
    await evaluate(`${link('grid','z')}.focus();true`);await browser('press','Enter');
    await wait(`document.querySelector('#cp-pos').textContent==='2 / 2'`);
    console.log('PASS: flow and grid elements open with the mouse, Tab and Enter, and Tab and Space; a long grid label opens the panel with the full label');
    // × で閉じる。会話パネルを開いていた場合は、閉じた後に開いた状態へ戻る。
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(`!${panelShown}`);
    await browser('find','role','button','click','--name','Open the conversation');
    await wait(conversationShown);
    await pressAt(link('seq','ask'));
    await wait(panelShown);
    assert.equal(await evaluate(conversationShown),false);
    // Conversation のタブで列が会話パネルに替わり、Code のタブで同じ要素の面へ戻る。同時には出ない。
    await pressAt(`document.querySelector('#cv-rail')`);
    await wait(conversationShown);
    assert.equal(await evaluate(panelShown),false);
    assert.equal(await evaluate(`document.querySelector('#rail-code').checkVisibility()`),true);
    await pressAt(`document.querySelector('#rail-code')`);
    await wait(panelShown);
    assert.equal(await evaluate(conversationShown),false);
    assert.equal((await evaluate(panelState)).name,'Reader → Server: Ask');
    await browser('press','Escape');
    await wait(conversationShown);
    assert.equal(await evaluate(panelShown),false);
    console.log('PASS: Close code and Esc restore the conversation to how it was, and the Conversation and Code tabs swap the column without showing both');
    await browser('find','role','button','click','--name','Close','--exact');
    await wait(`!${conversationShown}`);
    // 境界のドラッグとキーで面の幅が変わり、読み込み直しても面の幅と会話パネルの幅が別々に残る。
    await pressAt(link('seq','ask'));await wait(panelShown);
    const handle=await evaluate(`(()=>{const r=document.querySelector('#cp-resizer').getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);
    await browser('mouse','move',String(handle.x),String(handle.y));await browser('mouse','down');
    await browser('mouse','move',String(handle.x-60),String(handle.y));await browser('mouse','up');
    assert.equal(await evaluate(panelWidth),480);
    await evaluate(`document.querySelector('#cp-resizer').focus();true`);await browser('press','ArrowLeft');
    assert.equal(await evaluate(panelWidth),500);
    await browser('press','ArrowRight');await browser('press','ArrowRight');
    assert.equal(await evaluate(panelWidth),460);
    await browser('reload');
    await wait(`!!${link('seq','ask')}`);
    await pressAt(link('seq','ask'));await wait(panelShown);
    assert.equal(await evaluate(panelWidth),460);
    // 会話パネルの幅は面の幅に合わせて変わらず、初期幅の 366px（端のタブを含む列の幅）のまま。
    // タブで列を会話パネルに替えて測り、面へ戻す。
    await pressAt(`document.querySelector('#cv-rail')`);
    await wait(conversationShown);
    assert.equal(await evaluate(`Math.round(document.querySelector('#conversation').getBoundingClientRect().width)`),366);
    await pressAt(`document.querySelector('#rail-code')`);
    await wait(panelShown);
    assert.equal(await evaluate(panelWidth),460);
    console.log('PASS: dragging the panel edge and its arrow keys change the panel width, which survives a reload apart from the conversation width');
    // 面の Open in Code で Code の見方のその行へ移る。面は開いた見方のものなので、Code の見方には面も Code のタブも
    // 残らず、右の列は面を開く前の会話パネルの状態（畳んだまま）になる。Back to explanation で元の読み位置へ戻り、
    // 同じ要素の面が同じ位置（n / m）で開き直す。
    await browser('find','role','button','click','--name','Next ›');
    await wait(`document.querySelector('#cp-pos').textContent==='2 / 3'`);
    const panelBefore=await evaluate(panelState);
    const readingTop=await evaluate(`${scroller}.scrollTop`);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:6–7 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_6() {}'))`);
    assert.equal(await evaluate(panelGone),true,'the Code view shows neither the panel nor the Code tab');
    // 押したボタンは閉じた面と一緒に隠れるので、フォーカスは Back to explanation へ移り、キーボードで続けられる。
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label')})`),{body:false,label:'Back to explanation'},'focus moves to Back to explanation');
    assert.equal(await evaluate(conversationShown),false,'the conversation stays folded as before the panel was opened');
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation' && ${panelShown}`);
    await frames();
    assert.equal(await evaluate(`${scroller}.scrollTop`),readingTop);
    assert.deepEqual(await evaluate(panelState),panelBefore);
    assert.ok(await evaluate(`${link('seq','retry')}.classList.contains('current')`));
    console.log('PASS: Open in Code in the panel moves to the line in a Code view without the panel or its tab, and Back to explanation restores the reading position and reopens the panel on the same element');
    // 見方の切り替えでも同じ。Conversation のタブを選んでいても、移った先の右の列は面を開く前の状態（畳んだまま）になり、
    // 戻ると Conversation のタブを選んだまま面が開き直す。
    await evaluate(`document.querySelector('#review-views [data-review-view="code"]').click();true`);
    await wait(`document.body.dataset.reviewView==='code'`);
    assert.equal(await evaluate(panelGone),true,'switching to the Code view leaves no panel or Code tab');
    await evaluate(`document.querySelector('#review-views [data-review-view="explanation"]').click();true`);
    await wait(`document.body.dataset.reviewView==='explanation' && ${panelShown}`);
    assert.deepEqual(await evaluate(panelState),panelBefore);
    await pressAt(`document.querySelector('#cv-rail')`);
    await wait(conversationShown);
    await evaluate(`document.querySelector('#review-views [data-review-view="code"]').click();true`);
    await wait(`document.body.dataset.reviewView==='code'`);
    assert.equal(await evaluate(panelGone),true);
    assert.equal(await evaluate(conversationShown),false,'the column is as before the panel was opened');
    await evaluate(`document.querySelector('#review-views [data-review-view="explanation"]').click();true`);
    await wait(`document.body.dataset.reviewView==='explanation' && document.querySelector('#rail-code').checkVisibility()`);
    assert.equal(await evaluate(conversationShown),true);
    assert.equal(await evaluate(panelShown),false);
    await pressAt(`document.querySelector('#rail-code')`);
    await wait(panelShown);
    assert.deepEqual(await evaluate(panelState),panelBefore);
    console.log('PASS: switching views closes the panel and switching back reopens it on the same element with the same tab selected');
    // × か Esc で閉じた面は、見方を移って戻っても開き直さない。
    for (const closeWith of ['Close code','Escape']) {
      if (!(await evaluate(panelShown))) { await pressAt(link('seq','ask'));await wait(panelShown); }
      if (closeWith==='Escape') await browser('press','Escape');
      else await browser('find','role','button','click','--name','Close code','--exact');
      await wait(`!${panelShown}`);
      await evaluate(`document.querySelector('#review-views [data-review-view="code"]').click();true`);
      await wait(`document.body.dataset.reviewView==='code'`);
      await evaluate(`document.querySelector('#review-views [data-review-view="explanation"]').click();true`);
      await wait(`document.body.dataset.reviewView==='explanation'`);await frames();
      assert.equal(await evaluate(panelShown),false,`a panel closed with ${closeWith} is not reopened by switching views`);
      assert.equal(await evaluate(`document.querySelector('#rail-code').checkVisibility()`),false,`no Code tab after closing with ${closeWith}`);
    }
    await pressAt(link('seq','ask'));await wait(panelShown);
    console.log('PASS: a panel closed with Close code or Esc is not reopened when switching away and back');
    // 要素から開いたコードは、行を足して取り込み直すと Outdated になり、戻すと消える。
    const cardOutdated=`!!document.querySelector('#cp-cards .t-outdated-mark:not([hidden])')`;
    assert.equal(await evaluate(cardOutdated),false);
    await write(['// inserted',...changed]);
    await updateCode();
    await wait(cardOutdated);
    await write(changed);
    await updateCode();
    await wait(`!${cardOutdated}`);
    console.log('PASS: code opened from an element becomes Outdated after an inserted line and clears after reverting');
    // Code の見方へ移った後でファイルの内容を読めず理由を出して止まっても、押したボタンは閉じた面と一緒に隠れるので、
    // フォーカスは Back to explanation へ移る。内容の取得を失敗させたまま一覧を取り込み直し、内容を読んでいない状態で押す。
    await evaluate(`window.unwrappedFetch??=window.fetch; window.failedFileReads=0; window.fetch=(input,init)=> { if(String(input).includes('api/file/')) { failedFileReads++; return Promise.reject(new TypeError('Network connection lost')); } return unwrappedFetch(input,init); }; true`);
    await write(changed.map((line,i)=>i===39?'fn edited_40() {}':line));
    await updateCode();
    await wait(`!document.querySelector('#update-badge')?.checkVisibility() && !!document.querySelector('#cp-cards .line-reference-open:not(:disabled)')`);
    await frames();
    if (!(await evaluate(`document.querySelector('#overlay').hidden`))) {
      await evaluate(`document.querySelector('#overlay button[aria-label="Close"]').click();true`);
      await wait(`document.querySelector('#overlay').hidden`);
    }
    const failedBefore=await evaluate(`failedFileReads`);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:2–5 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && document.querySelector('#overlay .overlay-detail')?.textContent==='The target content could not be loaded.'`);
    await frames();
    assert.ok(await evaluate(`failedFileReads>${failedBefore}`),'the file content was requested after the view changed');
    assert.equal(await evaluate(panelGone),true,'the pressed button is hidden with the closed panel');
    assert.deepEqual(await evaluate(`({body:document.activeElement===document.body,label:document.activeElement?.getAttribute('aria-label') ?? null})`),{body:false,label:'Back to explanation'},'focus moves to Back to explanation when the move stops with a reason');
    await evaluate(`document.querySelector('#overlay button[aria-label="Close"]').click();true`);
    await wait(`document.querySelector('#overlay').hidden`);
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation' && ${panelShown}`);
    console.log('PASS: when Open in Code in the panel stops with a reason after moving to the Code view, focus moves to Back to explanation');
    // 内容を読む間に読者が画面に出ている別の操作へフォーカスを移していれば、移り終えてもそのまま。
    await evaluate(`window.fetch=(input,init)=> { if(String(input).includes('api/file/')) { window.fetch=unwrappedFetch; return new Promise(resolve=>{window.releaseFileRead=resolve;}).then(()=>unwrappedFetch(input,init)); } return unwrappedFetch(input,init); }; true`);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:2–5 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && typeof window.releaseFileRead==='function'`);
    // Back to explanation ではない、画面に出ている操作として Code のタブを選ぶ。
    const codeTab=`document.querySelector('#review-views [data-review-view="code"]')`;
    await evaluate(`${codeTab}.focus();window.releaseFileRead();true`);
    await wait(`Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_2() {}'))`);
    await frames();
    assert.equal(await evaluate(`document.activeElement===${codeTab}`),true,'focus stays on the control the reader chose during the move');
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation' && ${panelShown}`);
    console.log('PASS: a control the reader focuses while Open in Code is still moving keeps the focus');
    await write(changed);
    await updateCode();
    await wait(`!document.querySelector('#update-badge')?.checkVisibility()`);
    // 別表示の中の、参照を持つ要素も押せる。押すと別表示を閉じ、インラインで押したときと同じ面を右の列に開く。
    await browser('press','Escape');await wait(`!${panelShown}`);
    const seqInSeparateView={ids:['ask','retry','done'],labels:['Ask ‹›²','Plain','Retry ‹›','Done ‹›'],
      first:{id:'ask',state:{from:'SEQUENCE · Panel sequence',name:'Reader → Server: Ask',pos:'1 / 3',prev:true,next:false,paths:['src/a.rs:2–5 (new)','src/a.rs:10–12 (new)']}},
      second:{id:'retry',name:'Reader → Server: Retry'}};
    await pressInSeparateView(`${block('seq')}.querySelector('.part-diagram')`,id=>link('seq',id),seqInSeparateView);
    console.log('PASS: in the separate diagram view a drag moves the diagram, a mouse press and Enter on a referenced element close it and open the same panel beside the diagram, and plain elements are not pressable');
    // 幅 390px では下からのシートで開き、Prev / Next と Open in Code が使え、閉じられる。
    await browser('set','viewport','390','800');
    await frames();
    // 別表示の中で押したときも、下からのシートで開き、押した要素はシートの上に見える。
    await pressInSeparateView(`${block('seq')}.querySelector('.part-diagram')`,id=>link('seq',id),seqInSeparateView);
    console.log('PASS: at 390px a press in the separate diagram view closes it and opens the bottom sheet with the element visible above it');
    await pressAt(link('seq','ask'));
    await wait(panelShown);
    const sheet=await evaluate(`(()=>{const r=document.querySelector('#conversation').getBoundingClientRect();return {top:Math.round(r.top),bottom:Math.round(r.bottom),left:Math.round(r.left),width:Math.round(r.width)}})()`);
    assert.deepEqual(sheet,{top:400,bottom:800,left:0,width:390});
    assert.ok(await evaluate(`${link('seq','ask')}.getBoundingClientRect().bottom<=400`));
    await browser('find','role','button','click','--name','Next ›');
    assert.equal((await evaluate(panelState)).pos,'2 / 3');
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(`!${panelShown}`);
    // 面の高さを超える見出しでも、見出しの全文、Prev / Next、どの参照の Open in Code にも届く。
    await pressAt(link('tall','long'));
    await wait(`${panelShown} && document.querySelector('#cp-name').textContent===${JSON.stringify(`${tallLabels.from} → ${tallLabels.to}: ${tallLabels.message}`)}`);
    const inSheet=selector=>`(()=>{const e=${selector};const r=e.getBoundingClientRect();const s=document.querySelector('#conversation').getBoundingClientRect();return r.top>=s.top && r.bottom<=s.bottom && document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)?.closest('button')===e})()`;
    assert.equal(await evaluate(`document.querySelector('#cp-name').getBoundingClientRect().height>400`),true,'the heading is taller than the sheet');
    assert.equal(await evaluate(inSheet(`document.querySelector('#cp-next')`)),true,'Next stays in the sheet');
    for (const path of ['src/a.rs:16–17 (new)','src/a.rs:18–19 (new)']) {
      const open=`document.querySelector('#cp-cards button[aria-label="Open in Code: ${path}"]')`;
      await evaluate(`${open}.scrollIntoView({block:'nearest'});true`);await frames();
      assert.equal(await evaluate(inSheet(open)),true,`Open in Code for ${path} can be reached`);
    }
    await evaluate(`(()=>{const n=document.querySelector('#cp-name');let e=n.parentElement;while(e&&e.scrollHeight<=e.clientHeight)e=e.parentElement;e.scrollTop=e.scrollHeight;return true})()`);await frames();
    assert.equal(await evaluate(`(()=>{const n=document.querySelector('#cp-name').getBoundingClientRect();const s=document.querySelector('#conversation').getBoundingClientRect();return n.bottom<=s.bottom && document.elementFromPoint(n.x+8,n.bottom-6)?.closest('#cp-name')!==null})()`),true,'the end of the heading can be scrolled into view');
    await browser('find','role','button','click','--name','Next ›');
    assert.equal((await evaluate(panelState)).pos,'2 / 2');
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(`!${panelShown}`);
    await pressAt(link('seq','ask'));await wait(panelShown);
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:2–5 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_2() {}'))`);
    console.log('PASS: at 390px the panel opens as a bottom sheet of half the height, with Prev / Next, Open in Code and Close code, all reachable under a heading taller than the sheet');
    // 390px でも、移った Code の見方にはシートも Code のタブも残らず、Back to explanation でシートが同じ要素で開き直す。
    assert.equal(await evaluate(panelGone),true,'at 390px the Code view shows neither the sheet nor the Code tab');
    assert.equal(await evaluate(conversationShown),false);
    await browser('find','role','button','click','--name','Back to explanation');
    await wait(`document.body.dataset.reviewView==='explanation' && ${panelShown}`);
    assert.equal((await evaluate(panelState)).name,'Reader → Server: Ask');
    assert.equal((await evaluate(panelState)).pos,'1 / 3');
    assert.deepEqual(await evaluate(`(()=>{const r=document.querySelector('#conversation').getBoundingClientRect();return {top:Math.round(r.top),bottom:Math.round(r.bottom)}})()`),{top:400,bottom:800});
    console.log('PASS: at 390px Open in Code leaves no sheet in the Code view and Back to explanation reopens the sheet on the same element');
    // 返信の中の図の要素からも同じ面を開き、Conversation のタブで同じスレッドへ戻る（スレッドと書きかけを保つ）。
    await browser('set','viewport','1280','900');
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(`!${panelShown}`);
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    const question=await postJson(running.url,'api/comment',{op:'add_explanation',explanation_revision:1,block_id:'intro',body:'Where is this handled?'});
    const replySequence={...panelSequence,title:'Reply sequence',element_references:{ask:[lineRef(24,25)],done:[lineRef(26,27)]}};
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[
      {type:'reply',comment_id:question.id,parts:[{type:'text',body:'Here.'},replySequence]},
    ]})});
    const replyLink=item=>`document.querySelector('#cv-thread-body [data-element-id="${item}"]')`;
    // API で足したコメントは、読み込み直した画面の一覧に載る。
    await browser('reload');
    await wait(`!!${block('intro')}?.querySelector('.explanation-card')`);
    await evaluate(`${block('intro')}.querySelector('.explanation-card').click();true`);
    await wait(`!!${replyLink('ask')}`);
    await evaluate(`(()=>{const input=document.querySelector('#cv-reply-text');input.value='Draft kept';input.dispatchEvent(new Event('input'));return true})()`);
    const replyThread=async view=>{
      await pressAt(replyLink('ask'));
      await wait(panelShown);
      assert.equal(await evaluate(conversationShown),false,view);
      assert.deepEqual(await evaluate(panelState),{from:'SEQUENCE · Reply sequence',name:'Reader → Server: Ask',pos:'1 / 2',prev:true,next:false,paths:['src/a.rs:24–25 (new)']},view);
      assert.equal(await evaluate(`document.body.dataset.reviewView`),view);
      await pressAt(`document.querySelector('#cv-rail')`);
      await wait(conversationShown);
      assert.equal(await evaluate(panelShown),false,view);
      assert.ok(await evaluate(`document.querySelector('#cv-thread').checkVisibility() && document.querySelector('#cv-thread').textContent.includes('Where is this handled?')`),view);
      assert.equal(await evaluate(`document.querySelector('#cv-reply-text').value`),'Draft kept',view);
      await pressAt(`document.querySelector('#rail-code')`);
      await wait(panelShown);
      assert.equal((await evaluate(panelState)).name,'Reader → Server: Ask',view);
      await browser('find','role','button','click','--name','Close code','--exact');
      await wait(conversationShown);
      assert.ok(await evaluate(`document.querySelector('#cv-thread').checkVisibility()`),view);
    };
    await replyThread('explanation');
    // 返信の図の要素から開いた面を Esc で閉じると、スレッドを描き直しても、フォーカスは押した要素（描き直した図の同じ要素）へ戻る。
    await pressAt(replyLink('ask'));
    await wait(panelShown);
    await browser('press','Escape');
    await wait(conversationShown);
    const focusedAsk=`(()=>{const a=document.activeElement;return a.isConnected&&document.querySelector('#cv-thread-body').contains(a)&&a.getAttribute('role')==='button'&&a.dataset.elementId==='ask';})()`;
    await wait(focusedAsk,5000).catch(()=>{});
    assert.equal(await evaluate(focusedAsk),true,`closing returns focus to the pressed element in the thread: ${await evaluate(`document.activeElement.outerHTML.slice(0,120)`)}`);
    console.log('PASS: closing the panel opened from a reply diagram returns focus to the pressed element in the redrawn thread');
    // 返信の図を拡大して動かした後に発言が届き、スレッドを描き直しても、図は同じ倍率と位置のまま。
    const replySvg=`${replyLink('ask')}.closest('.part-diagram-surface').querySelector('svg')`;
    await evaluate(`(()=>{const d=${replyLink('ask')}.closest('.part-diagram');window.__kemiZoomed=d;d.querySelector('button[aria-label="Zoom in"]').click();const s=d.querySelector('.part-diagram-surface');s.focus();s.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true}));return true})()`);
    const zoomed=await evaluate(`${replySvg}.style.transform`);
    assert.notEqual(zoomed,'translate(0px, 0px) scale(1)');
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'message',body:'Redraw the zoomed diagram.'}]})});
    await wait(`!window.__kemiZoomed.isConnected && !!${replyLink('ask')}`);
    await wait(`${replySvg}.style.transform===${JSON.stringify(zoomed)}`,5000).catch(()=>{});
    assert.equal(await evaluate(`${replySvg}.style.transform`),zoomed,'the zoomed and moved reply diagram keeps its view after the thread is redrawn');
    console.log('PASS: a zoomed and moved reply diagram keeps its view when a message redraws the thread');
    // 返信の図を別表示で開いている間にスレッドを描き直しても（発言が届く）、別表示を閉じるとフォーカスは画面にある
    // スレッドの中へ戻り、別表示の中で要素を押すと、描き直した図の要素から面を開く。
    const separately=async()=>{
      await evaluate(`(()=>{const b=${replyLink('ask')}.closest('.part-diagram').querySelector('button[aria-label="Open diagram separately"]');window.__kemiEnlarge=b;b.click();return true})()`);
      await wait(`!!document.querySelector('dialog text[data-message-label]')`);
      await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'message',body:'Redraw the thread.'}]})});
      await wait(`!window.__kemiEnlarge.isConnected && !!${replyLink('ask')}`);
    };
    await separately();
    await browser('find','role','button','click','--name','Close diagram','--exact');
    await wait(`!document.querySelector('dialog')`);
    assert.equal(await evaluate(`(()=>{const a=document.activeElement;return a.isConnected&&a!==document.body&&document.querySelector('#cv-thread').contains(a);})()`),true,`closing the separate view returns focus into the thread: ${await evaluate(`document.activeElement.outerHTML.slice(0,120)`)}`);
    console.log('PASS: closing the separate view of a reply diagram after the thread was redrawn returns focus into the thread');
    await separately();
    await evaluate(`document.querySelector('dialog [data-element-id="ask"]').focus();true`);
    await browser('press','Enter');
    await wait(`!document.querySelector('dialog') && ${panelShown}`);
    assert.equal((await evaluate(panelState)).name,'Reader → Server: Ask');
    await browser('press','Escape');
    await wait(conversationShown);
    await wait(focusedAsk,5000).catch(()=>{});
    assert.equal(await evaluate(focusedAsk),true,`after a press in the separate view of a redrawn diagram, closing the panel returns focus to the element in the thread: ${await evaluate(`document.activeElement.outerHTML.slice(0,120)`)}`);
    console.log('PASS: a press in the separate view after the thread was redrawn opens the panel from the redrawn diagram');
    // 面が会話パネルを覆っている間に届いた返信は新着のまま。Close code で会話パネルが出ると、出たスレッドの返信は読んだことになる。
    const unreadShown=`({rail:!document.querySelector('#cv-unread').hidden,head:!document.querySelector('#cv-head-unread').hidden})`;
    assert.deepEqual(await evaluate(unreadShown),{rail:false,head:false},'nothing is new before the panel covers the conversation');
    await pressAt(replyLink('ask'));
    await wait(panelShown);
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[{type:'reply',comment_id:question.id,body:'While covered.'}]})});
    await wait(`!document.querySelector('#cv-unread').hidden`);
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(`${conversationShown} && document.querySelector('#cv-thread-body').textContent.includes('While covered.')`);
    assert.deepEqual(await evaluate(unreadShown),{rail:false,head:false},'the reply shown when the conversation comes back is read');
    console.log('PASS: a reply that arrived while the panel covered the thread is read once Close code shows the thread');
    // 返信の図の別表示で押しても、その返信の保存した行で同じ面を開く（面は会話パネルと交代するので、押した要素は隠れる）。
    await pressInSeparateView(`${replyLink('ask')}.closest('.part-diagram')`,replyLink,{ids:['ask','done'],labels:['Ask ‹›','Plain','Retry','Done ‹›'],
      first:{id:'ask',state:{from:'SEQUENCE · Reply sequence',name:'Reader → Server: Ask',pos:'1 / 2',prev:true,next:false,paths:['src/a.rs:24–25 (new)']},rows:['fn line_24() {}','fn line_25() {}']},
      second:{id:'done',name:'Server → Reader: Done'},visible:false});
    await wait(conversationShown);
    console.log('PASS: a press in the separate view of a reply diagram opens the panel with the reply\'s saved lines');
    await evaluate(`document.querySelector('[data-review-view="code"]').click();true`);
    await wait(`document.body.dataset.reviewView==='code'`);
    await wait(`!!${replyLink('ask')}`);
    await replyThread('code');
    // Code の見方で返信の図から開いた面は Code の見方のもの。Explanation へ移ると閉じ、Code へ戻ると開き直す。
    await pressAt(replyLink('ask'));
    await wait(panelShown);
    await evaluate(`document.querySelector('#review-views [data-review-view="explanation"]').click();true`);
    await wait(`document.body.dataset.reviewView==='explanation'`);
    assert.equal(await evaluate(panelGone),true,'the Explanation view shows no panel opened in the Code view');
    assert.ok(await evaluate(`document.querySelector('#cv-thread').checkVisibility()`),'the thread is shown again');
    await evaluate(`document.querySelector('#review-views [data-review-view="code"]').click();true`);
    await wait(`document.body.dataset.reviewView==='code' && ${panelShown}`);
    assert.deepEqual(await evaluate(panelState),{from:'SEQUENCE · Reply sequence',name:'Reader → Server: Ask',pos:'1 / 2',prev:true,next:false,paths:['src/a.rs:24–25 (new)']});
    await browser('find','role','button','click','--name','Close code','--exact');
    await wait(conversationShown);
    console.log('PASS: a diagram in a reply opens the same panel in the Explanation and Code views, and the Conversation tab returns to the same thread with its draft');
    // 開き直すのは Back to explanation と見方の切り替えだけ。スレッドからコメントしたブロックへ移ったときは、
    // 覚えていた面を開き直さずに忘れ、そのブロックを見せる。
    const sheetClosed=`document.querySelector('#conversation').dataset.open!=='true'`;
    // コメントしたブロックの始まりが、本文の枠の中に見えている（ブロックは枠より高い）。
    const commentedShown=`(()=>{const r=${block('intro')}.getBoundingClientRect();const f=${scroller}.getBoundingClientRect();return r.top>=f.top-1 && r.top<=f.bottom-100})()`;
    const toView=async view=>{
      await evaluate(`document.querySelector('#review-views [data-review-view="${view}"]').click();true`);
      await wait(`document.body.dataset.reviewView==='${view}'`);await frames();
    };
    // 本文を最後までスクロールし、コメントしたブロックを枠の外へ出しておく。ブロックが見えるのは、移る操作がそこまでスクロールしたときだけ。
    const scrollAway=async()=>{
      await evaluate(`${scroller}.scrollTop=${scroller}.scrollHeight;true`);await frames();
      assert.equal(await evaluate(commentedShown),false,'the commented block is out of the frame before going to it');
    };
    const showCommentedBlock=async()=>{
      if (await evaluate(`innerWidth<720`)) { await evaluate(`document.querySelector('#btn-comments').click();true`);await wait(`document.querySelector('#conversation').dataset.open==='true'`); }
      if (!(await evaluate(`document.querySelector('#cv-thread').checkVisibility() && document.querySelector('#cv-thread').textContent.includes('Where is this handled?')`))) {
        if (await evaluate(`document.querySelector('#cv-thread').checkVisibility()`)) await evaluate(`document.querySelector('#cv-thread-head .cv-back').click();true`);
        await evaluate(`Array.from(document.querySelectorAll('#cv-items .cv-card')).find(b=>b.querySelector('.cv-first')?.textContent==='Where is this handled?').click();true`);
      }
      await wait(`document.querySelector('#cv-thread-head .cv-go')?.checkVisibility()`);
      await evaluate(`document.querySelector('#cv-thread-head .cv-go').click();true`);
      await wait(`document.body.dataset.reviewView==='explanation' && !!${block('intro')}`);await frames();
    };
    await browser('set','viewport','390','800');
    await frames();
    if (!(await evaluate(sheetClosed))) { await evaluate(`document.querySelector('#cv-close').click();true`);await wait(sheetClosed); }
    await toView('explanation');
    await pressAt(link('seq','ask'));await wait(panelShown);
    await scrollAway();
    // 狭い画面には端のタブが無く、Comments のボタンでシートを Conversation に替える。
    await evaluate(`document.querySelector('#btn-comments').click();true`);await wait(`${conversationShown} && !${panelShown}`);
    await toView('code');
    assert.equal(await evaluate(panelGone),true);
    await showCommentedBlock();
    assert.equal(await evaluate(`${sheetClosed} && !${panelShown}`),true,'at 390px no sheet covers the commented block');
    assert.equal(await evaluate(commentedShown),true,'at 390px the commented block is visible');
    await toView('code');await toView('explanation');
    assert.equal(await evaluate(`${sheetClosed} && !${panelShown}`),true,'at 390px the forgotten panel is not reopened by a later switch');
    await browser('set','viewport','1280','900');
    await frames();
    await toView('explanation');
    await pressAt(link('seq','ask'));await wait(panelShown);
    await scrollAway();
    await toView('code');
    assert.equal(await evaluate(panelGone),true);
    await showCommentedBlock();
    assert.equal(await evaluate(panelShown),false,'going to the commented block does not reopen the panel with the Code tab');
    assert.equal(await evaluate(commentedShown),true,'the commented block is visible');
    await toView('code');await toView('explanation');
    assert.equal(await evaluate(panelShown),false,'the panel forgotten on going to the commented block is not reopened by a later switch');
    console.log('PASS: going to the commented block from a thread does not reopen the remembered panel or its sheet, and forgets it for later switches');
    // スレッドの引用の図からも、コメントの元の説明版の保存した行で面を開く。
    await postJson(running.url,'api/comment',{op:'add_explanation',explanation_revision:1,block_id:'seq',body:'Which code sends this?'});
    await browser('reload');
    await evaluate(`document.querySelector('#explanation-return').click();true`);
    await wait(`!!${block('seq')}?.querySelector('.explanation-card')`);
    await evaluate(`${block('seq')}.querySelector('.explanation-card').click();true`);
    const quoteLink=`document.querySelector('#cv-thread [data-element-id="retry"]')`;
    await wait(`!!${quoteLink}`);
    await pressAt(quoteLink);
    await wait(panelShown);
    assert.equal((await evaluate(panelState)).name,'Reader → Server: Retry');
    assert.deepEqual(await evaluate(`Array.from(document.querySelectorAll('#cp-cards .saved-line-text')).map(e=>e.textContent)`),['fn line_6() {}','fn line_7() {}']);
    await wait(`!!document.querySelector('#cp-cards .line-reference-open:not(:disabled)')`);
    assert.equal(await evaluate(`!!document.querySelector('#cp-cards .t-outdated-mark:not([hidden])')`),false);
    await browser('press','Escape');
    await wait(conversationShown);
    console.log('PASS: a diagram quoted in a thread opens the panel with the lines saved for the commented revision');
  } finally {
    await close();
    if (running) await stopKemi(running);
  }
  // --live のレビューのページの見方でも、発言の中の図の要素から面を開き、Conversation のタブで戻る。
  root=await temporaryDirectory('kemi-explanation-panel-live-');
  state=await temporaryDirectory('kemi-explanation-panel-live-state-');
  const dev=createServer((_,res)=>{res.setHeader('Content-Type','text/html');res.end('<html><body><h1>Live page</h1></body></html>')});
  await new Promise(resolve=>dev.listen(0,'127.0.0.1',resolve));
  try {
    await mkdir(join(root,'src'));await write(source);
    await run('git',['init','-q',root]);await run('git',['-C',root,'add','src/a.rs']);
    await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
    await write(changed);
    running=await start(['--live',`http://127.0.0.1:${dev.address().port}/`]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`document.querySelector('#live-stage')?.checkVisibility()`);
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    await kemiOutput(binary,['reply',id],{cwd:root,env:isolatedEnvironment(state),input:JSON.stringify({writes:[
      {type:'message',parts:[{type:'text',body:'Live diagram'},panelFlow]},
    ]})});
    await browser('reload');
    await wait(`document.querySelector('#live-stage')?.checkVisibility()`);
    await evaluate(`document.querySelector('button[aria-label^="Conversation ("]').click();true`);
    const liveLink=`document.querySelector('#cv-list [data-element-id="c"]')`;
    await wait(`!!${liveLink}`);
    await pressAt(liveLink);
    await wait(panelShown);
    assert.equal(await evaluate(conversationShown),false);
    assert.equal((await evaluate(panelState)).name,'Finish');
    assert.ok(await evaluate(`document.querySelector('#live-stage').checkVisibility()`));
    await pressAt(`document.querySelector('#cv-rail')`);
    await wait(conversationShown);
    assert.ok(await evaluate(`!!${liveLink}`));
    await pressAt(`document.querySelector('#rail-code')`);
    await wait(panelShown);
    await browser('press','Escape');
    await wait(conversationShown);
    console.log('PASS: in the --live Page view a diagram in a message opens the panel and the Conversation tab returns to the conversation');
    // --live でタブを押すと、ページ側の見方の同期が先に走る。その同期も読者の見方の切り替えの一部なので、
    // Page の見方で開いた面は Code の見方で閉じ、Page のタブで戻ると同じ要素・同じ位置で開き直す。
    await pressAt(liveLink);
    await wait(panelShown);
    const livePanel=await evaluate(panelState);
    await pressAt(`document.querySelector('#review-views [data-review-view="code"]')`);
    await wait(`document.body.dataset.reviewView==='code'`);await frames();
    assert.equal(await evaluate(panelGone),true,'the Code view shows neither the panel opened in the Page view nor the Code tab');
    await pressAt(`document.querySelector('#review-views [data-review-view="page"]')`);
    await wait(`document.body.dataset.reviewView==='page'`);await frames();
    assert.equal(await evaluate(panelShown),true,'the Page tab reopens the panel opened in the Page view');
    assert.deepEqual(await evaluate(`({name:document.querySelector('#cp-name').textContent,pos:document.querySelector('#cp-pos').textContent})`),{name:livePanel.name,pos:livePanel.pos},'the reopened panel shows the same element and position');
    console.log('PASS: in --live the Code tab closes the panel opened in the Page view and the Page tab reopens it on the same element');
    // 説明から移っていないので Back to explanation は出ない。面の Open in Code で Code の見方へ移ると、押したボタンは
    // 閉じた面と一緒に隠れるので、フォーカスは移った先の見方のタブへ移る。
    await browser('find','role','button','click','--name','Open in Code: src/a.rs:30–31 (new)','--exact');
    await wait(`document.body.dataset.reviewView==='code' && Array.from(document.querySelectorAll('[data-kemi-row]')).some(e=>e.textContent.includes('fn line_30() {}'))`);
    assert.equal(await evaluate(`document.querySelector('#explanation-return').getAttribute('aria-label')`),'Explanation','no Back to explanation is shown');
    assert.equal(await evaluate(`document.activeElement===document.querySelector('#review-views [data-review-view="code"]')`),true,'focus moves to the tab of the Code view');
    console.log('PASS: in --live Open in Code in a panel opened in the Page view moves focus to the Code view tab when there is no Back to explanation');
  } finally {
    await close();
    if (running) await stopKemi(running);
    dev.close();
  }
  // 面を開いたまま同じ見方で説明の新しい版を開くと、面はその版の図の同じ要素を出し、その要素に面の印が付く。
  // 新しい版でその要素が参照を持たなければ、面を閉じる（開き直さない規則と同じ）。
  root=await temporaryDirectory('kemi-explanation-panel-revision-');
  state=await temporaryDirectory('kemi-explanation-panel-revision-state-');
  try {
    await mkdir(join(root,'src'));await write(source);
    await run('git',['init','-q',root]);await run('git',['-C',root,'add','src/a.rs']);
    await run('git',['-C',root,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','fixture']);
    await write(changed);
    await writeFile(join(root,'explanation.json'),JSON.stringify({sections}));
    running=await start(['--worktree','--explanation',join(root,'explanation.json')]);
    await browser('set','viewport','1280','900');await browser('open',running.url);
    await wait(`!!${link('seq','ask')}`);
    const id=(await readdir(join(state,'kemi','sessions'))).find(name=>name.endsWith('.endpoint')).slice(0,-9);
    const cli=(...args)=>kemiOutput(binary,args,{cwd:root,env:isolatedEnvironment(state)});
    const publish=async (revision,sequence)=>{
      const current=JSON.parse(await cli('explain',id,'--context'));
      const next=[{...sections[0],blocks:sections[0].blocks.map(b=>b.id==='seq'?{...b,part:sequence}:b)}];
      await writeFile(join(root,'update.json'),JSON.stringify({expected_revision:current.explanation_revision,base_display_version:current.diff_display_version,sections:next}));
      await cli('explain',id,'--file',join(root,'update.json'));
      await wait(`Array.from(document.querySelectorAll('button')).some(e=>e.textContent.includes('Open explanation revision ${revision}'))`);
      await browser('find','role','button','click','--name',`Open explanation revision ${revision}`);
    };
    await pressAt(link('seq','ask'));
    await wait(panelShown);
    // 版 2 は Retry の参照を外し、Ask のラベルを変える。
    const {retry,...kept}=panelSequence.element_references;
    const renamed=JSON.parse(JSON.stringify(panelSequence).replace('"label":"Ask"','"label":"Ask again"'));
    await publish(2,{...renamed,element_references:kept});
    await wait(`!!${link('seq','ask')} && Array.from(${block('seq')}.querySelectorAll('text[data-message-label]')).some(e=>e.textContent.startsWith('Ask again'))`);
    await frames();
    assert.deepEqual(await evaluate(`({panel:${panelShown},name:document.querySelector('#cp-name').textContent,pos:document.querySelector('#cp-pos').textContent})`),{panel:true,name:'Reader → Server: Ask again',pos:'1 / 2'},'the panel shows the element of the opened revision');
    assert.equal(await evaluate(`${link('seq','ask')}.classList.contains('current')`),true,'the element of the opened revision carries the current mark');
    console.log('PASS: opening a new explanation revision with the panel open shows that revision\'s element in the panel and marks it as current');
    // 版 3 は Ask の参照を外す。
    const {ask,...withoutAsk}=kept;
    await publish(3,{...renamed,element_references:withoutAsk});
    await wait(`!${link('seq','ask')}`);
    await frames();
    assert.equal(await evaluate(panelGone),true,'the panel closes when the opened revision has no references on the element');
    console.log('PASS: opening a revision where the element lost its references closes the panel');
  } finally {
    await close();
    if (running) await stopKemi(running);
  }
}
