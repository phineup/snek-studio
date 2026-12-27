// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// About window: shows the proprietary notice (NOTICE) and the license text (LICENSE).

import { useEffect, useState } from "react";
import { api, errorText, type About } from "../lib/api";

export const COPYRIGHT = "Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.";

export function AboutPage() {
  const [about, setAbout] = useState<About>();
  const [err, setErr] = useState<string>();
  useEffect(() => {
    api
      .about()
      .then(setAbout)
      .catch((e) => setErr(errorText(e)));
  }, []);
  return (
    <div className="page about">
      <h1>
        snek-studio <span className="muted small">{about?.version}</span>
      </h1>
      <p>
        <b>{COPYRIGHT}</b>
      </p>
      <p>This application is proprietary to Phineup. It is not open source.</p>
      {err && <div className="alert alert-error">{err}</div>}
      {about && (
        <>
          <h3>Notice</h3>
          <pre className="notice">{about.notice}</pre>
          <details>
            <summary>License</summary>
            <pre className="notice">{about.license}</pre>
          </details>
        </>
      )}
    </div>
  );
}
