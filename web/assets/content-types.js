// @ts-check
// 抜粋のパーツと保存した行の型（R-EXPLANATION-EXCERPT、R-EXPLANATION-LINES）。図の型の
// diagrams/types.js は書き換えないので、図の外のパーツの型はここに置く。型だけで、どこからも import しない。

/**
 * @typedef {{type:'code',unit:string|null,group_id:string,path:string,side:'old'|'new',start_line:number,end_line:number}} LineReference
 * @typedef {{type:'excerpt',reference:LineReference,title?:string}} Excerpt
 * @typedef {{kind:'unchanged'|'add'|'delete',old_line:number|null,new_line:number|null,text:string}} SavedLine
 * @typedef {{excerpt?: SavedLine[], elements?: Record<string, SavedLine[][]>}} PartLines
 * @typedef {{outdated:boolean, reason:string|null}} LineStatus
 * @typedef {Record<string, LineReference[]>} ElementReferences
 * @typedef {{element_references?: ElementReferences}} WithElementReferences
 * @typedef {import('./diagrams/types.js').Message & {id?: string}} IdentifiedMessage
 * @typedef {{condition:string,messages:IdentifiedMessage[]}} IdentifiedBranch
 * @typedef {Omit<import('./diagrams/types.js').Sequence, 'events'> & {events:(IdentifiedMessage|{type:'alt',branches:IdentifiedBranch[],gap_after?:number}|{type:'loop',condition:string,messages:IdentifiedMessage[],gap_after?:number})[]}} IdentifiedSequence
 * @typedef {Exclude<import('./diagrams/types.js').Part, import('./diagrams/types.js').Sequence> | IdentifiedSequence | Excerpt} ContentPart
 * @typedef {{id: string, label: string}} ReferencedElement
 */

export {};
