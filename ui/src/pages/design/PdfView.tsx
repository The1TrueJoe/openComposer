// A driver's PDF documentation, drawn with pdf.js rather than the webview's own viewer (Linux
// WebKitGTK has none). Loaded on demand: pdf.js is large and few drivers ship a PDF.
// The legacy build runs on the older WebKit the Linux and older macOS apps get.
import { getDocument, GlobalWorkerOptions, type PDFDocumentProxy } from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import { useEffect, useRef, useState } from "react";
import { Spinner } from "../../components/controls";

GlobalWorkerOptions.workerSrc = workerUrl;

// Past this, the rest of a long manual is left to "Show more".
const PAGE_STEP = 20;

function bytesOf(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export default function PdfView({ data }: { data: string }) {
  const [pdf, setPdf] = useState<PDFDocumentProxy | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [shown, setShown] = useState(PAGE_STEP);

  useEffect(() => {
    const task = getDocument({ data: bytesOf(data), enableXfa: false, stopAtErrors: false });
    task.promise.then(setPdf, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
    return () => void task.destroy();
  }, [data]);

  if (error) return <p className="dim">The PDF couldn't be read: {error}</p>;
  if (!pdf) return <div className="flow-wait"><Spinner /></div>;
  const pages = Math.min(shown, pdf.numPages);
  return (
    <div className="pdf-view">
      {Array.from({ length: pages }, (_, i) => <PdfPage key={i} pdf={pdf} n={i + 1} />)}
      {pages < pdf.numPages && (
        <button className="act" onClick={() => setShown((s) => s + PAGE_STEP)}>Show more ({pdf.numPages - pages} pages left)</button>
      )}
    </div>
  );
}

/** One page, drawn at the pane's width once it scrolls near view. */
function PdfPage({ pdf, n }: { pdf: PDFDocumentProxy; n: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [near, setNear] = useState(false);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const io = new IntersectionObserver((es) => es.some((e) => e.isIntersecting) && setNear(true), { rootMargin: "600px" });
    io.observe(el);
    return () => io.disconnect();
  }, []);

  useEffect(() => {
    const el = canvas.current;
    if (!near || !el) return;
    let cancel = () => {};
    let dead = false;
    pdf.getPage(n).then((page) => {
      if (dead) return;
      const width = el.parentElement?.clientWidth || 800;
      const base = page.getViewport({ scale: 1 });
      const ratio = window.devicePixelRatio || 1;
      const viewport = page.getViewport({ scale: (width / base.width) * ratio });
      el.width = Math.floor(viewport.width);
      el.height = Math.floor(viewport.height);
      el.style.aspectRatio = `${viewport.width} / ${viewport.height}`;
      const task = page.render({ canvas: el, viewport });
      cancel = () => task.cancel();
      task.promise.catch(() => {});
    });
    return () => {
      dead = true;
      cancel();
    };
  }, [near, pdf, n]);

  return <canvas ref={canvas} className="pdf-page" aria-label={`Page ${n}`} />;
}
