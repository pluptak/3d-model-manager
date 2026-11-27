// Tag chips with an input: Enter or comma adds, Backspace on an empty input removes the last tag,
// and existing tags autocomplete. The backend normalises (lowercase, no '#', spaces → '-').

import { useId, useState } from "react";
import { Icon } from "./Icon";

export function TagEditor({ tags, suggestions, onChange }: { tags: string[]; suggestions: string[]; onChange: (tags: string[]) => void }) {
  const [draft, setDraft] = useState("");
  const listId = useId();

  const add = (raw: string) => {
    const t = raw.trim();
    if (t && !tags.includes(t.toLowerCase())) onChange([...tags, t]);
    setDraft("");
  };

  return (
    <div className="tag-editor">
      {tags.map((t) => (
        <span key={t} className="chip">
          {t}
          <button className="chip-x" onClick={() => onChange(tags.filter((x) => x !== t))} aria-label={`Remove tag ${t}`}>
            <Icon name="x" size={12} />
          </button>
        </span>
      ))}
      <input
        list={listId}
        value={draft}
        placeholder={tags.length ? "" : "Add a tag"}
        aria-label="Add a tag"
        onChange={(e) => {
          const v = e.target.value;
          if (v.endsWith(",")) add(v.slice(0, -1));
          else setDraft(v);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            add(draft);
          } else if (e.key === "Backspace" && !draft && tags.length) {
            onChange(tags.slice(0, -1));
          }
        }}
        onBlur={() => draft.trim() && add(draft)}
      />
      <datalist id={listId}>
        {suggestions
          .filter((s) => !tags.includes(s))
          .map((s) => (
            <option key={s} value={s} />
          ))}
      </datalist>
    </div>
  );
}
