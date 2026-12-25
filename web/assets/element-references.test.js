import test from 'node:test';
import assert from 'node:assert/strict';
import { referencedElements, elementStep, elementMark, withElementMarks, keepMarkWhole } from './element-references.js';

/** @typedef {import('./content-types.js').ContentPart & import('./content-types.js').WithElementReferences} Part */
/** @returns {import('./content-types.js').LineReference} */
const ref = (/** @type {number} */ start) => ({type:'code',unit:null,group_id:'worktree',path:'a.rs',side:'new',start_line:start,end_line:start});

test('elements_with_references_are_ordered_as_written_for_each_diagram_kind', () => {
  /** @type {Part} */
  const sequence = {type:'sequence',title:'S',role:'example',
    participants:[{id:'q',label:'Queue'},{id:'d',label:'Dispatcher'}],
    events:[
      {type:'message',id:'take',from:'q',to:'d',label:'take',kind:'call'},
      {type:'alt',branches:[{condition:'ok',messages:[{type:'message',id:'ack',from:'d',to:'q',label:'ack',kind:'call'}]},{condition:'no',messages:[{type:'message',from:'d',to:'q',label:'none',kind:'return'}]}]},
      {type:'loop',condition:'again',messages:[{type:'message',id:'retry',from:'d',to:'q',label:'retry',kind:'call'}]},
    ],
    element_references:{retry:[ref(3)],take:[ref(1)],ack:[ref(2)]}};
  assert.deepEqual(referencedElements(sequence), [
    {id:'take',label:'Queue → Dispatcher: take'},
    {id:'ack',label:'Dispatcher → Queue: ack'},
    {id:'retry',label:'Dispatcher → Queue: retry'},
  ]);
  /** @type {Part} */
  const flow = {type:'flow',title:'F',role:'example',nodes:[{id:'b',kind:'process',label:'B'},{id:'a',kind:'process',label:'A'},{id:'c',kind:'process',label:'C'}],edges:[],
    element_references:{a:[ref(1)],b:[ref(2)]}};
  assert.deepEqual(referencedElements(flow).map(e => e.id), ['b','a']);
  /** @type {Part} */
  const grid = {type:'diagram',title:'G',role:'example',source:'| a | b |\nb = Second\nz = Last defined\na = First\nb -> a : edge',
    element_references:{a:[ref(1)],b:[ref(2)],z:[ref(3)]}};
  assert.deepEqual(referencedElements(grid), [{id:'b',label:'Second'},{id:'z',label:'Last defined'},{id:'a',label:'First'}]);
});

test('prev_is_unavailable_at_the_first_element_and_next_at_the_last', () => {
  const order = [{id:'a',label:'A'},{id:'b',label:'B'},{id:'c',label:'C'}];
  assert.deepEqual(elementStep(order, 'a'), {position:1,total:3,previous:null,next:'b'});
  assert.deepEqual(elementStep(order, 'b'), {position:2,total:3,previous:'a',next:'c'});
  assert.deepEqual(elementStep(order, 'c'), {position:3,total:3,previous:'b',next:null});
});

test('the mark is ‹› for one reference and adds a superscript count for two to eight', () => {
  assert.deepEqual([1,2,3,8].map(elementMark), ['‹›','‹›²','‹›³','‹›⁸']);
});

test('marks are joined after the labels of referenced elements only, so wrapping never leaves a mark alone, and the input is unchanged', () => {
  /** @type {Part} */
  const flow = {type:'flow',title:'F',role:'example',nodes:[{id:'a',kind:'process',label:'A'},{id:'b',kind:'process',label:'B'}],edges:[],
    element_references:{a:[ref(1),ref(2)]}};
  const marked = withElementMarks(flow);
  assert.deepEqual(marked.type === 'flow' && marked.nodes.map(n => n.label), ['A\u2060‹›²','B']);
  assert.equal(flow.nodes[0].label, 'A');
  /** @type {Part} */
  const sequence = {type:'sequence',title:'S',role:'example',participants:[{id:'q',label:'Q'}],
    events:[{type:'loop',condition:'c',messages:[{type:'message',id:'m',from:'q',to:'q',label:'self',kind:'call'},{type:'message',from:'q',to:'q',label:'plain',kind:'call'}]}],
    element_references:{m:[ref(1)]}};
  const markedSequence = withElementMarks(sequence);
  assert.deepEqual(markedSequence.type === 'sequence' && markedSequence.events[0].type === 'loop' && markedSequence.events[0].messages.map(m => m.label), ['self\u2060‹›','plain']);
});

test('an_element_whose_id_is_an_inherited_object_name_has_references_only_when_they_are_given_for_it', () => {
  for (const id of ['constructor', 'hasOwnProperty']) {
    /** @type {(import('./content-types.js').ElementReferences | undefined)[]} */
    const tables = [undefined, {}, {other:[ref(1)]}];
    for (const element_references of tables) {
      /** @type {Part[]} */
      const parts = [
        {type:'flow',title:'F',role:'example',nodes:[{id,kind:'process',label:'Node'},{id:'other',kind:'process',label:'Other'}],edges:[],element_references},
        {type:'sequence',title:'S',role:'example',participants:[{id:'p',label:'P'}],events:[{type:'message',id,from:'p',to:'p',label:'Node',kind:'call'},{type:'message',id:'other',from:'p',to:'p',label:'Other',kind:'call'}],element_references},
        {type:'diagram',title:'G',role:'example',source:`| ${id} | other |\n${id} = Node\nother = Other`,element_references},
      ];
      for (const part of parts) {
        assert.equal(referencedElements(part).some((element) => element.id === id), false, `${part.type} ${id}`);
        const marked = /** @type {any} */ (withElementMarks(part));
        const labels = part.type === 'flow' ? marked.nodes.map((/** @type {any} */ n) => n.label) : part.type === 'sequence' ? marked.events.map((/** @type {any} */ e) => e.label) : [];
        assert.equal(labels.includes('Node'), part.type !== 'diagram', `${part.type} ${id} label`);
      }
    }
    /** @type {Part} */
    const given = {type:'flow',title:'F',role:'example',nodes:[{id,kind:'process',label:'Node'}],edges:[],element_references:{[id]:[ref(1)]}};
    assert.deepEqual(referencedElements(given), [{id,label:'Node'}]);
  }
});

test('drawn lines that cut the mark or leave it alone at a line head get the whole mark back after the last label character, keeping the line count', () => {
  const j = '\u2060';
  // 空白の無いラベルは文字の単位で折り返されるので、印の中や印の前でも切れる。
  assert.deepEqual(keepMarkWhole([`処理を待つ${j}‹`, '›']), ['処理を待', `つ${j}‹›`]);
  assert.deepEqual(keepMarkWhole([`dispatchQueue${j}‹›`, '²']), ['dispatchQueu', `e${j}‹›²`]);
  assert.deepEqual(keepMarkWhole([`処理を待つ${j}`, '‹›³']), ['処理を待', `つ${j}‹›³`]);
  assert.deepEqual(keepMarkWhole(['長い長い', `処理を待つ${j}‹`, '›']), ['長い長い', '処理を待', `つ${j}‹›`]);
});

test('drawn lines that already end with a label character and the whole mark, or carry no mark, are left as they are', () => {
  const j = '\u2060';
  for (const lines of [['take the ', `next job${j}‹›²`], [`ok${j}‹›`], ['plain', 'label'], ['a ‹› in the middle', 'end']]) {
    assert.deepEqual(keepMarkWhole(lines), lines);
  }
});
