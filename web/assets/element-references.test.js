import test from 'node:test';
import assert from 'node:assert/strict';
import { referencedElements, elementStep, elementMark, withElementMarks } from './element-references.js';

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

test('marks are added after the labels of referenced elements only and the input is unchanged', () => {
  /** @type {Part} */
  const flow = {type:'flow',title:'F',role:'example',nodes:[{id:'a',kind:'process',label:'A'},{id:'b',kind:'process',label:'B'}],edges:[],
    element_references:{a:[ref(1),ref(2)]}};
  const marked = withElementMarks(flow);
  assert.deepEqual(marked.type === 'flow' && marked.nodes.map(n => n.label), ['A ‹›²','B']);
  assert.equal(flow.nodes[0].label, 'A');
  /** @type {Part} */
  const sequence = {type:'sequence',title:'S',role:'example',participants:[{id:'q',label:'Q'}],
    events:[{type:'loop',condition:'c',messages:[{type:'message',id:'m',from:'q',to:'q',label:'self',kind:'call'},{type:'message',from:'q',to:'q',label:'plain',kind:'call'}]}],
    element_references:{m:[ref(1)]}};
  const markedSequence = withElementMarks(sequence);
  assert.deepEqual(markedSequence.type === 'sequence' && markedSequence.events[0].type === 'loop' && markedSequence.events[0].messages.map(m => m.label), ['self ‹›','plain']);
});
