// A G-code file's print info and embedded thumbnail (docs/spec.md, "G-code").

import { useEffect, useState } from "react";
import { api, type GcodeInfo } from "../api";

export function GcodeCard({ modelId, rel }: { modelId: number; rel: string }) {
  const [info, setInfo] = useState<GcodeInfo | null>(null);
  const [image, setImage] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let url: string | null = null;
    let cancelled = false;
    const loc = { type: "store" as const, modelId, rel };
    api
      .gcodeInfo(loc)
      .then(async (i) => {
        if (cancelled) return;
        setInfo(i);
        if (i.thumbnail) {
          const bytes = await api.readEmbedded(loc);
          if (cancelled) return;
          url = URL.createObjectURL(new Blob([bytes]));
          setImage(url);
        }
      })
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [modelId, rel]);

  const rows: [string, string | null][] = info
    ? [
        ["Print time", info.printSeconds !== null ? duration(info.printSeconds) : null],
        [
          "Filament",
          [info.filamentGrams !== null ? `${info.filamentGrams.toFixed(1)} g` : null, info.filamentMeters !== null ? `${info.filamentMeters.toFixed(2)} m` : null]
            .filter(Boolean)
            .join(" · ") || null,
        ],
        ["Material", info.material],
        ["Layer height", info.layerHeight !== null ? `${info.layerHeight} mm` : null],
        ["Printer", info.printer],
        ["Slicer", info.slicer],
      ]
    : [];

  return (
    <div className="gcode-card" data-gcode={rel}>
      <div className="gcode-title" title={rel}>
        {rel}
      </div>
      <div className="gcode-body">
        {image && <img src={image} alt="" />}
        {failed ? (
          <p className="subtle">Couldn't read this file.</p>
        ) : !info ? (
          <p className="subtle">Reading…</p>
        ) : rows.some(([, v]) => v) ? (
          <dl>
            {rows
              .filter(([, v]) => v)
              .map(([k, v]) => (
                <div key={k}>
                  <dt>{k}</dt>
                  <dd>{v}</dd>
                </div>
              ))}
          </dl>
        ) : (
          <p className="subtle">No print info in this file.</p>
        )}
      </div>
    </div>
  );
}

function duration(seconds: number): string {
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.round((seconds % 3600) / 60);
  return [d ? `${d}d` : "", h ? `${h}h` : "", `${m}m`].filter(Boolean).join(" ");
}
