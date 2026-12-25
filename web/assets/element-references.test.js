import test from 'node:test';
import assert from 'node:assert/strict';
import { referencedElements, elementStep, elementMark, withElementMarks, keepMarkWhole, shownParts, findShownPart, panelsAfterViewChange } from './element-references.js';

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

/** @returns {Part} */
const flowWith = (/** @type {Record<string, any>} */ references) => ({type:'flow',title:'F',role:'example',nodes:[{id:'a',kind:'process',label:'A'},{id:'b',kind:'process',label:'B'}],edges:[],element_references:references});

test('shown_parts_list_explanation_blocks_replies_messages_and_thread_quotes_with_their_saved_lines', () => {
  const block = flowWith({a:[ref(1)]}), reply = flowWith({b:[ref(2)]}), quote = flowWith({a:[ref(3)]}), message = flowWith({a:[ref(4)]});
  const reading = {sections:[{blocks:[{id:'intro',part:{type:'text',body:'x'}},{id:'f',part:block}]}],lines:{f:{elements:{a:[[]]}}}};
  const comments = [{id:'c1',body:'Why?',quote_lines:{elements:{a:[[]]}},explanation:{quote:{block:{part:quote}}},
    replies:[{id:'r1',parts:[{type:'text',body:'Here'},reply],lines:{'1':{elements:{b:[[]]}}}}]}];
  const messages = [{id:'m1',parts:[message]}];
  assert.deepEqual(shownParts(reading, comments, messages).map(({key, part, lines}) => [key, part, lines]), [
    ['block:intro', reading.sections[0].blocks[0].part, null],
    ['block:f', block, reading.lines.f],
    ['quote:c1', quote, comments[0].quote_lines],
    ['post:r1:0', comments[0].replies[0].parts[0], null],
    ['post:r1:1', reply, comments[0].replies[0].lines['1']],
    ['post:m1:0', message, null],
  ]);
  assert.deepEqual(shownParts(null, [], []), []);
});

test('the_remembered_diagram_is_found_as_it_was_or_by_its_place_while_the_element_keeps_references', () => {
  const kept = flowWith({a:[ref(1)]});
  const candidates = [{key:'block:f', part:kept, lines:null}];
  assert.equal(findShownPart(candidates, {part:kept, key:'block:f', element:'a'})?.part, kept);
  // 説明が差し替わっても、同じ場所の図の要素がまだ参照を持てば、その図で開き直す。
  const replaced = flowWith({a:[ref(5)]});
  const lines = {elements:{a:[[]]}};
  assert.deepEqual(findShownPart([{key:'block:f', part:replaced, lines}], {part:kept, key:'block:f', element:'a'}), {key:'block:f', part:replaced, lines});
  // 要素が参照を失った、場所が無くなった、のどちらかなら開き直さない。
  assert.equal(findShownPart([{key:'block:f', part:flowWith({b:[ref(1)]}), lines:null}], {part:kept, key:'block:f', element:'a'}), null);
  assert.equal(findShownPart([{key:'block:g', part:flowWith({a:[ref(1)]}), lines:null}], {part:kept, key:'block:f', element:'a'}), null);
  assert.equal(findShownPart([], {part:kept, key:null, element:'a'}), null);
});

test('leaving_a_view_remembers_its_panel_and_coming_back_reopens_it', () => {
  const panel = {view:/** @type {'explanation'} */ ('explanation'), element:'a'};
  const left = panelsAfterViewChange(panel, {}, 'code');
  assert.deepEqual(left, {parked:{explanation:panel}, reopen:null});
  assert.deepEqual(panelsAfterViewChange(null, left.parked, 'page'), {parked:{explanation:panel}, reopen:null});
  assert.deepEqual(panelsAfterViewChange(null, left.parked, 'explanation'), {parked:{}, reopen:panel});
});

test('each_view_keeps_its_own_panel_and_staying_in_the_view_changes_nothing', () => {
  /** @typedef {{view: 'explanation' | 'code' | 'page', element: string}} Remembered */
  /** @type {Remembered} */
  const mine = {view:'code', element:'b'};
  /** @type {Remembered} */
  const other = {view:'explanation', element:'a'};
  assert.deepEqual(panelsAfterViewChange(mine, {explanation:other}, 'explanation'), {parked:{code:mine}, reopen:other});
  assert.deepEqual(panelsAfterViewChange(mine, {explanation:other}, 'code'), {parked:{explanation:other}, reopen:null});
});
