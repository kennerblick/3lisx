import { type CertificateState, getCertificates, getSites, type Site } from "../api.ts";
import { conditionOf } from "../certificates.ts";
import { Loading } from "../Loading.tsx";
import { texts } from "../texts.ts";
import { showTime } from "../time.ts";
import { useLoad } from "../useLoad.ts";

async function load() {
  const [certificates, sites] = await Promise.all([getCertificates(), getSites()]);
  return { certificates, sites };
}

export function Certificates() {
  const { content, failure, reload } = useLoad(load);
  return (
    <>
      <h1>{texts.certificates}</h1>
      {!content && <Loading failure={failure} reload={reload} />}
      {content?.certificates.length === 0 && <p>{texts.noCertificates}</p>}
      <ul className="cards">
        {content?.certificates.map((certificate) => (
          <li key={certificate.name}>
            <Card certificate={certificate} sites={content.sites} />
          </li>
        ))}
      </ul>
    </>
  );
}

function Card({ certificate, sites }: { certificate: CertificateState; sites: Site[] }) {
  const { name, acme, expires } = certificate;
  const condition = conditionOf(certificate);
  const hosts = sites.filter((site) => site.certificate === name).flatMap((site) => site.hosts);
  return (
    <>
      <h2>{name}</h2>
      <p className="hint">{[...new Set(hosts)].join(", ")}</p>
      <p className={condition === "valid" ? undefined : "attention"}>
        {texts.certificateStates[condition]}
      </p>
      {expires && (
        <p>
          {texts.expires}: {showTime(expires)}
        </p>
      )}
      <p className="hint">{acme ? texts.automatic : texts.fromFiles}</p>
    </>
  );
}
