import { DOCS } from "@/lib/docs";

export function DocsPage() {
  return (
    <article className="page prose" lang="en">
      <div className="page-word" aria-hidden="true">DOCS</div>
      <p className="kicker">Spec, in public</p>
      <h1 className="display-line" style={{ fontSize: "clamp(3rem, 8vw, 6rem)" }}>{DOCS.title}</h1>
      <p>{DOCS.lede}</p>
      {DOCS.blocks.map((block) => (
        <section key={block.heading}>
          <h3>{block.heading}</h3>
          <p>{block.body}</p>
        </section>
      ))}
    </article>
  );
}
