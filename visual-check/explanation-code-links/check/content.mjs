// 見本（sample/layout.html）と同じ内容を、作った画面に出すための入力。差分の行は見本の FILES から読み、
// 説明の文と図は見本の HTML を写して JSON にした。見本の内容は仮の内容。

import { readFile } from 'node:fs/promises';

/** 見本の FILES の 1 ファイル分を、旧側と新側の全文と、«名前〜»名前 で囲んだ範囲（新側の行番号）にする。 */
function parseFile(spec) {
  const rows = [];
  const marks = {};
  const open = {};
  let oldLine = spec.old;
  let newLine = spec.new;
  for (const line of spec.text.replace(/^\n/, '').split('\n')) {
    if (line[0] === '«') { open[line.slice(1)] = rows.length; continue; }
    if (line[0] === '»') { marks[line.slice(1)] = { from: open[line.slice(1)], to: rows.length }; continue; }
    const sign = line === '' ? ' ' : line[0];
    rows.push({ sign, text: line.slice(1), old: sign === '+' ? null : oldLine++, nw: sign === '-' ? null : newLine++ });
  }
  marks['*'] = { from: 0, to: rows.length };
  // 見本は差分の途中から始まる。行番号が見本と同じになるよう、その前を埋める行で満たす。
  const padding = (count) => Array.from({ length: count - 1 }, (_, i) => `// ${spec.path} line ${i + 1}`);
  const old = [...padding(spec.old), ...rows.filter((r) => r.sign !== '+').map((r) => r.text)];
  const neu = [...padding(spec.new), ...rows.filter((r) => r.sign !== '-').map((r) => r.text)];
  const range = (mark, side = 'new') => {
    const numbers = rows.slice(marks[mark].from, marks[mark].to).map((r) => (side === 'old' ? r.old : r.nw)).filter((n) => n != null);
    return { start: numbers[0], end: numbers[numbers.length - 1] };
  };
  return { path: spec.path, old: `${old.join('\n')}\n`, new: `${neu.join('\n')}\n`, range };
}

/** 見本の HTML から FILES の定義を取り出す。見本のスクリプトのこの部分は、値だけを並べた式。 */
export async function sampleFiles(layoutPath) {
  const html = await readFile(layoutPath, 'utf8');
  const start = html.indexOf('const FILES = {');
  const end = html.indexOf('\n  };', start);
  const literal = html.slice(start + 'const FILES = '.length, end + 4);
  const files = Function(`return (${literal});`)();
  return Object.fromEntries(Object.entries(files).map(([key, spec]) => [key, parseFile(spec)]));
}

/** 作業ツリーのレビューの、見本の参照 "file#mark" と同じ範囲のコードの参照。`side` の行番号で指す。 */
function reference(files, key, side = 'new') {
  const [file, mark] = key.split('#');
  const { start, end } = files[file].range(mark, side);
  return { type: 'code', unit: null, group_id: 'worktree', path: files[file].path, side, start_line: start, end_line: end };
}

/** 見本の説明を写した文書。ブロックの id は見本の data-block と同じにする（位置を合わせるときに使う）。 */
export function explanation(files) {
  const ref = (key, side) => reference(files, key, side);
  const text = (id, body, references = []) => ({ id, part: { type: 'text', body }, references });
  const sequence = {
    type: 'sequence',
    title: '失敗した配送の再試行',
    role: 'example',
    participants: [{ id: 'queue', label: 'Queue' }, { id: 'dispatcher', label: 'Dispatcher' }, { id: 'endpoint', label: 'Endpoint' }],
    events: [
      { type: 'message', id: 'take', from: 'queue', to: 'dispatcher', label: 'take due job', kind: 'call' },
      { type: 'message', id: 'post', from: 'dispatcher', to: 'endpoint', label: 'POST payload · 10 s timeout', kind: 'call' },
      { type: 'message', from: 'endpoint', to: 'dispatcher', label: '503 / timeout', kind: 'return' },
      { type: 'message', id: 'enqueue', from: 'dispatcher', to: 'queue', label: 'enqueue retry at now + backoff', kind: 'call' },
      { type: 'message', id: 'dead', from: 'dispatcher', to: 'queue', label: 'dead-letter after attempt 6', kind: 'call' },
    ],
    element_references: {
      take: [ref('queue#take')],
      post: [ref('http#post')],
      enqueue: [ref('dispatcher#attempt'), ref('queue#enqueue')],
      dead: [ref('dead#put')],
    },
  };
  const flow = {
    type: 'flow',
    title: '再試行の判定',
    role: 'example',
    canvas: { width: 640, height: 480 },
    nodes: [
      { id: 'finished', kind: 'start', label: 'Attempt finished', position: { x: 320, y: 31 } },
      { id: 'read', kind: 'process', label: 'Read the outcome', position: { x: 320, y: 94 } },
      { id: 'retry', kind: 'decision', label: 'Retry?', position: { x: 320, y: 200 } },
      { id: 'backoff', kind: 'process', label: 'Compute backoff', position: { x: 130, y: 314 } },
      { id: 'enqueue', kind: 'process', label: 'Enqueue retry', position: { x: 130, y: 388 } },
      { id: 'dead', kind: 'process', label: 'Move to dead letters', position: { x: 510, y: 314 } },
      { id: 'done', kind: 'end', label: 'Done', position: { x: 320, y: 451 } },
    ],
    edges: [
      { from: 'finished', to: 'read' },
      { from: 'read', to: 'retry' },
      { from: 'retry', to: 'backoff', from_port: 'west', to_port: 'north', via: [{ x: 130, y: 200 }], label: { text: 'yes' } },
      { from: 'retry', to: 'dead', from_port: 'east', to_port: 'north', via: [{ x: 510, y: 200 }], label: { text: 'no' } },
      { from: 'backoff', to: 'enqueue' },
      { from: 'enqueue', to: 'done', from_port: 'south', to_port: 'west', via: [{ x: 130, y: 451 }] },
      { from: 'dead', to: 'done', from_port: 'south', to_port: 'east', via: [{ x: 510, y: 451 }] },
    ],
    element_references: {
      read: [ref('dispatcher#send')],
      retry: [ref('retry#classify')],
      backoff: [ref('retry#backoff')],
      enqueue: [ref('queue#enqueue')],
      dead: [ref('dead#put')],
    },
  };
  return {
    sections: [
      {
        id: 's1',
        title: '目的と判断の要点',
        blocks: [
          text('s1-b1', 'これまでは 5xx だけを即座にもう一度送り、それでも失敗したら捨てていた。配送先の再起動やレート制限の数分間に届いた Webhook は失われていた。\n\n- 再試行するのは、タイムアウト、接続失敗、5xx、408、429。\n- 間隔は 2 の試行回数乗の秒に揺らぎを足し、1 時間で頭打ちにする。\n- 6 回目でも失敗したら、最後の応答と試行回数を付けて dead letter に移す。'),
          text('s1-b2', '**確認してほしい点**\n\n429 の Retry-After はまだ見ていない。固定の backoff で足りるか、それとも今回入れるべきか。'),
        ],
      },
      {
        id: 's2',
        title: '失敗した配送が送り直されるまで',
        blocks: [
          text('s2-b1', 'Dispatcher は Queue から期限の来たジョブを 1 件取り、配送先へ送る。失敗の種類を判定し、再試行するなら次の時刻を付けて Queue に戻す。図のメッセージを押すと、その処理のコードが開く。'),
          { id: 's2-b2', part: sequence, references: [ref('dispatcher#*')] },
          text('s2-b3', '配送先からの応答（503 やタイムアウト）は外部の振る舞いなので、対応するコードはない。図でもこのメッセージだけは押せない。'),
        ],
      },
      {
        id: 's3',
        title: '送り直すかどうかの判定',
        blocks: [
          text('s3-b1', '判定は `retry::classify` に集めた。送り直しても結果が変わらない 4xx は、試行回数に関係なくすぐに dead letter へ移す。'),
          { id: 's3-b2', part: flow, references: [] },
          text('s3-b4', '### 判定の本体\n\n前は `_ => false` で 5xx 以外をまとめて諦めていた。今回、タイムアウトと 408、429 を再試行の側に足し、試行回数の上限を定数 `MAX_ATTEMPTS` に移した。'),
          // 見本はこの抜粋を、範囲の頭の消した行から出している。保存した行は指した側の行番号が範囲に
          // 入る最初の行から始まるので、旧側の行番号で指して、消した行を範囲に入れる（行は見本と同じになる）。
          { id: 's3-x1', part: { type: 'excerpt', title: '応答の種類で行き先を決める', reference: ref('retry#classify', 'old') }, references: [] },
          text('s3-b3', '### 間隔の上限\n\n6 回目の試行までの待ち時間は合計で約 1 分。上限の 1 時間に届くのは試行回数の上限を増やしたときだけで、今の設定では効かない。上限を残したのは、設定で回数を増やしたときに間隔が際限なく伸びないようにするため。'),
          { id: 's3-x2', part: { type: 'excerpt', reference: ref('retry#backoff') }, references: [] },
        ],
      },
      {
        id: 's4',
        title: '検証',
        blocks: [
          text('s4-b1', '- 応答の種類ごとの判定は表駆動のテストで全部の分岐を通している。\n- backoff は揺らぎの乱数を固定して、間隔と上限を確認している。\n- 配送先のモックサーバーで 503 を 6 回返し、dead letter に移ることを確認している。'),
        ],
      },
    ],
  };
}

/** 見本の会話（モックの初期データ）。人のコメントと、エージェントの返信。 */
export const threads = [
  {
    block: 's1-b2',
    selection: { text: '429 の Retry-After はまだ見ていない。', occurrence: 0 },
    body: '今回は固定の backoff で足りると思う。Retry-After は別の変更で入れてほしい。',
    replies: ['了解。確認してほしい点を「今回は見送る」に直した版 2 を出す。'],
  },
  {
    block: 's2-b2',
    selection: null,
    body: '6 回目の後に dead letter へ移すとき、最後の応答は何が残る？ タイムアウトのときも残る？',
    replies: [],
  },
];

/** 見本が「説明を受け取った後に変わった」とするコード（queue#enqueue と retry#backoff）。その範囲の 1 行を書き換える。 */
export const laterEdits = [
  { file: 'queue', from: '            .bind(job.attempt)', to: '            .bind(i64::from(job.attempt))' },
  { file: 'retry', from: '.min(3600)', to: '.min(7200)' },
];
