// The latest published release, read from GitHub when the site is built (the site rebuilds
// when a release is published). Falls back to the releases page if GitHub doesn't answer.

export const REPO = "The1TrueJoe/openComposer";
export const RELEASES = `https://github.com/${REPO}/releases`;

export interface Asset { name: string; url: string; size: number }
export interface Release { tag: string; name: string; published: string | null; url: string; assets: Asset[] }

export async function latest(): Promise<Release | null> {
  try {
    const headers: Record<string, string> = { accept: "application/vnd.github+json", "user-agent": "opencomposer-site" };
    if (process.env.GITHUB_TOKEN) headers.authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
    const r = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers });
    if (!r.ok) return null;
    const j = await r.json();
    return {
      tag: j.tag_name, name: j.name ?? j.tag_name, published: j.published_at ?? null, url: j.html_url,
      assets: (j.assets ?? []).map((a: { name: string; browser_download_url: string; size: number }) => ({ name: a.name, url: a.browser_download_url, size: a.size })),
    };
  } catch {
    return null;
  }
}

export interface Download { platform: string; label: string; note: string; asset: Asset | null }

/** The installers people pick from, by file name. */
export function downloads(r: Release | null): Download[] {
  const find = (re: RegExp) => r?.assets.find((a) => re.test(a.name)) ?? null;
  return [
    { platform: "macos", label: "macOS", note: "Apple silicon and Intel, .dmg", asset: find(/universal\.dmg$|\.dmg$/) },
    { platform: "windows", label: "Windows", note: "Windows 10 and 11, installer", asset: find(/setup\.exe$|\.exe$/) },
    { platform: "linux", label: "Linux (x86_64)", note: "AppImage", asset: find(/amd64\.AppImage$|x86_64\.AppImage$/) },
    { platform: "linux", label: "Linux (ARM64)", note: "AppImage", asset: find(/aarch64\.AppImage$|arm64\.AppImage$/) },
    { platform: "linux", label: "Debian / Ubuntu", note: "x86_64 .deb", asset: find(/amd64\.deb$/) },
    { platform: "linux", label: "Fedora / RHEL", note: "x86_64 .rpm", asset: find(/x86_64\.rpm$/) },
  ];
}

export const mb = (n: number) => `${(n / 1_048_576).toFixed(0)} MB`;
