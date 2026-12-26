/** A source's or app's artwork, from openComposer's artwork cache; the driver's icon (or `fallback`)
 *  until it arrives or when there is none. */

import type { ItemKind, KindLabel } from "../api";
import { useArt } from "../lib/sources";
import { cx } from "../lib/ui";
import { DriverIcon } from "./icons";

export function SourceArt({ art, item, driver, kind = "proxy", size = 22, className, fallback }: {
  /** An artwork key from list_source_content. */
  art?: string | null;
  /** Or an item: the picture navigators show for it. */
  item?: number | null;
  driver?: string | null;
  kind?: KindLabel | ItemKind;
  size?: number;
  className?: string;
  /** Drawn instead of the driver's icon when there is no picture. */
  fallback?: React.ReactNode;
}) {
  const url = useArt(art, item);
  if (url) return <img className={cx("src-art", className)} src={url} width={size} height={size} alt="" draggable={false} />;
  if (fallback) return <>{fallback}</>;
  return <DriverIcon driver={driver} kind={kind} proxy={driver?.replace(/\.c4[iz]$/i, "")} size={size} className={className} />;
}
