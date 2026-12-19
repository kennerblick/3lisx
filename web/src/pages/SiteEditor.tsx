import { useState } from "react";
import {
  type Edit,
  type Edited,
  editConfiguration,
  getCertificates,
  getConfiguration,
  getListeners,
  getLogins,
  getSites,
  getUpstreams,
  type Problem,
} from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Loading } from "../Loading.tsx";
import { type Draft, draftOf, editOf, newDraft, type Parts } from "../sites/draft.ts";
import { Review } from "../Review.tsx";
import { SiteForm } from "../sites/SiteForm.tsx";
import { texts } from "../texts.ts";
import { messageOf, useLoad } from "../useLoad.ts";

async function load(): Promise<Parts> {
  const [sites, listeners, certificates, upstreams, logins] = await Promise.all([
    getSites(),
    getListeners(),
    getCertificates(),
    getUpstreams(),
    getLogins(),
  ]);
  return { sites, listeners, certificates, upstreams, logins };
}

/** Changes the site with this name, or creates one without a name. */
export function SiteEditor({ name, mayActivate }: { name?: string; mayActivate: boolean }) {
  const { content, failure, reload } = useLoad(load);
  const site = content?.sites.find((one) => one.name === name);
  const found = name === undefined || site !== undefined;
  return (
    <>
      <h1>{name ?? texts.newSite}</h1>
      {!content && <Loading failure={failure} reload={reload} />}
      {content && !found && <Failure text={texts.noSuchSite} />}
      {content && found && (
        <Editor
          parts={content}
          start={site && name ? draftOf(site) : newDraft()}
          isNew={!name}
          mayActivate={mayActivate}
        />
      )}
    </>
  );
}

interface EditorProperties {
  parts: Parts;
  start: Draft;
  isNew: boolean;
  mayActivate: boolean;
}

/** First the form, then the comparison that is activated. */
function Editor({ parts, start, isNew, mayActivate }: EditorProperties) {
  const [draft, setDraft] = useState(start);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [failure, setFailure] = useState("");
  const [review, setReview] = useState<{ before: string; edited: Edited }>();

  const check = async (edit: Edit) => {
    setFailure("");
    setProblems([]);
    try {
      const [before, edited] = await Promise.all([getConfiguration(), editConfiguration(edit)]);
      if (edited.valid) {
        setReview({ before: before.text, edited });
      } else {
        setProblems(edited.problems.filter(({ severity }) => severity === "error"));
      }
    } catch (error) {
      setFailure(messageOf(error));
    }
  };

  if (review) {
    return (
      <Review
        {...review}
        next="sites"
        mayActivate={mayActivate}
        onBack={() => setReview(undefined)}
      />
    );
  }
  const known = parts.sites.findIndex((site) => site.name === draft.name);
  return (
    <>
      <SiteForm
        draft={draft}
        parts={parts}
        isNew={isNew}
        problems={problems}
        place={`site[${known < 0 ? parts.sites.length : known}]`}
        onChange={setDraft}
        onSubmit={() => check(editOf(draft, parts))}
        onRemove={() => check({ site: { [draft.name]: null } })}
      />
      {failure && <Failure text={failure} />}
    </>
  );
}
