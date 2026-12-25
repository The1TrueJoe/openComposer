// The parts of elkjs's bundled build that the connections graph uses.
declare module "elkjs/lib/elk.bundled.js" {
  interface ElkPort { id: string; width?: number; height?: number; x?: number; y?: number; layoutOptions?: Record<string, string> }
  interface ElkNode {
    id: string; x?: number; y?: number; width?: number; height?: number;
    layoutOptions?: Record<string, string>; ports?: ElkPort[]; children?: ElkNode[];
    edges?: { id: string; sources: string[]; targets: string[] }[];
  }
  export default class ELK {
    constructor(options?: Record<string, unknown>);
    layout(graph: ElkNode): Promise<ElkNode>;
  }
}
