import { useState } from "react";
import { endSession, getSessions, type Session } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Loading } from "../Loading.tsx";
import { texts } from "../texts.ts";
import { showTime } from "../time.ts";
import { messageOf, useLoad } from "../useLoad.ts";

/** Where the user is logged in. */
export function Sessions() {
  const { content, failure, reload } = useLoad(getSessions);
  const [refusal, setRefusal] = useState("");

  const end = (id: string) => {
    setRefusal("");
    endSession(id).then(reload, (error: unknown) => setRefusal(messageOf(error)));
  };

  return (
    <>
      <h1>{texts.sessions}</h1>
      <p>{texts.sessionsHint}</p>
      {refusal && <Failure text={refusal} />}
      {!content && <Loading failure={failure} reload={reload} />}
      <ul className="cards">
        {content?.map((session) => (
          <li key={session.id}>
            <Card session={session} onEnd={() => end(session.id)} />
          </li>
        ))}
      </ul>
    </>
  );
}

function Card({ session, onEnd }: { session: Session; onEnd: () => void }) {
  const { client, created, used, current } = session;
  return (
    <>
      <h2>{client || texts.unknownAddress}</h2>
      <p>
        {texts.loggedIn}: {showTime(created)}
      </p>
      <p>
        {texts.lastUsed}: {showTime(used)}
      </p>
      {current ? (
        <p className="hint">{texts.thisSession}</p>
      ) : (
        <button type="button" className="quiet" onClick={onEnd}>
          {texts.endSession}
        </button>
      )}
    </>
  );
}
