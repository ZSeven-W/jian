import { NodeContent } from '@kit.ArkUI';
export const dispatch: (content: NodeContent, kind: number, x: number, y: number, a: number,
  b: number, modifiers: number, text: string) => number;
export const webViews: (content: NodeContent) => string;
