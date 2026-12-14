import DOMPurify from "dompurify";
import { marked } from "marked";
import { useMemo } from "react";

/** Markdown, rendered and sanitised: the agent's text comes from a model that read the project,
 *  and a device name or a driver's own strings could carry HTML. Links open in the browser
 *  (main.tsx). `breaks` keeps a chat reply's single line breaks; release notes don't want them. */
export function Markdown({ text, breaks = true, className }: { text: string; breaks?: boolean; className?: string }) {
  const html = useMemo(() => DOMPurify.sanitize(marked.parse(text, { async: false, gfm: true, breaks }) as string), [text, breaks]);
  return <div className={className ? `md ${className}` : "md"} dangerouslySetInnerHTML={{ __html: html }} />;
}
