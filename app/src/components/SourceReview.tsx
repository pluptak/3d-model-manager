// The review of details read from a model's source page (docs/spec.md, "Details from the source
// URL"): the title as the model's name, the designer, tags and the description, each ticked or not.
// Nothing is saved until Save. What would replace something already typed starts unticked.

import { useEffect, useState } from "react";
import { useApp, type SourceReview as Review } from "../store";

export function SourceReview() {
  const review = useApp((s) => s.sourceReview);
  if (!review) return null;
  return <ReviewDialog key={`${review.modelId}|${review.found.site}|${review.found.title}`} review={review} />;
}

function ReviewDialog({ review }: { review: Review }) {
  const { applySource } = useApp.getState();
  const { found, folder, designer: currentDesigner, notes, tags: currentTags } = review;

  const [name, setName] = useState(found.title ?? "");
  const [useName, setUseName] = useState(!!found.title && found.title.toLowerCase() !== folder.toLowerCase());
  const [useDesigner, setUseDesigner] = useState(!!found.designer && !currentDesigner.trim());
  const newTags = found.tags.filter((t) => !currentTags.includes(t));
  const [tags, setTags] = useState<Set<string>>(() => new Set(newTags));
  const [useDescription, setUseDescription] = useState(!!found.description && !notes.includes(found.description.slice(0, 80)));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && void applySource(null);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [applySource]);

  const toggleTag = (t: string) => {
    const next = new Set(tags);
    if (next.has(t)) next.delete(t);
    else next.add(t);
    setTags(next);
  };
  const nothing = !(useName && name.trim()) && !useDesigner && tags.size === 0 && !useDescription;

  const save = () =>
    void applySource({
      name: useName && name.trim() ? name.trim() : undefined,
      designer: useDesigner && found.designer ? found.designer : undefined,
      tags: [...tags],
      description: useDescription && found.description ? found.description : undefined,
    });

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && void applySource(null)}>
      <div className="dialog source-review" role="dialog" aria-modal="true" aria-labelledby="source-title">
        <h2 id="source-title">Details from {found.site}</h2>
        <p className="intro">Tick what to keep. Nothing is saved until you choose Save.</p>

        {found.title && (
          <div className="source-field">
            <label className="check-line">
              <input type="checkbox" checked={useName} onChange={(e) => setUseName(e.target.checked)} data-source="name" />
              <b>Rename the model</b>
              <span className="subtle">from “{folder}”</span>
            </label>
            <input
              className="dialog-input"
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                setUseName(true);
              }}
              aria-label="New model name"
            />
          </div>
        )}

        {found.designer && (
          <div className="source-field">
            <label className="check-line">
              <input type="checkbox" checked={useDesigner} onChange={(e) => setUseDesigner(e.target.checked)} data-source="designer" />
              <b>Designer:</b> {found.designer}
              {currentDesigner.trim() && currentDesigner !== found.designer && <span className="subtle">(replaces “{currentDesigner}”)</span>}
            </label>
          </div>
        )}

        {found.tags.length > 0 && (
          <div className="source-field">
            <div className="check-line">
              <b>Tags</b>
              <span className="subtle">click to leave one out</span>
              <span className="toolbar-spacer" />
              {newTags.length > 1 && (
                <>
                  <button className="link" onClick={() => setTags(new Set(newTags))}>
                    All
                  </button>
                  <button className="link" onClick={() => setTags(new Set())}>
                    None
                  </button>
                </>
              )}
            </div>
            <div className="source-tags">
              {found.tags.map((t) =>
                currentTags.includes(t) ? (
                  <span key={t} className="chip" title="Already has this tag">
                    {t} ✓
                  </span>
                ) : (
                  <button key={t} className={`chip ${tags.has(t) ? "active" : ""}`} aria-pressed={tags.has(t)} onClick={() => toggleTag(t)} data-tag={t}>
                    {t}
                  </button>
                ),
              )}
            </div>
          </div>
        )}

        {found.description && (
          <div className="source-field">
            <label className="check-line">
              <input type="checkbox" checked={useDescription} onChange={(e) => setUseDescription(e.target.checked)} data-source="description" />
              <b>Add the description to the notes</b>
            </label>
            <div className="source-description">{found.description}</div>
          </div>
        )}

        <div className="dialog-actions">
          <button className="ghost-button" onClick={() => void applySource(null)}>
            Cancel
          </button>
          <button className="primary" onClick={save} disabled={nothing} data-source="save">
            Save
          </button>
        </div>
      </div>
    </div>
  );
}
