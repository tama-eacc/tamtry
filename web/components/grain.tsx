export function Grain() {
  return (
    <>
      <svg className="grain" width="100%" height="100%" preserveAspectRatio="none" aria-hidden="true">
        <filter id="tamtry-grain">
          <feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="4" stitchTiles="stitch" />
        </filter>
        <rect width="100%" height="100%" filter="url(#tamtry-grain)" />
      </svg>
      <svg className="paper" width="100%" height="100%" preserveAspectRatio="none" aria-hidden="true">
        <filter id="tamtry-paper">
          <feTurbulence type="fractalNoise" baseFrequency="0.04" numOctaves="2" stitchTiles="stitch" />
        </filter>
        <rect width="100%" height="100%" filter="url(#tamtry-paper)" />
      </svg>
    </>
  );
}
