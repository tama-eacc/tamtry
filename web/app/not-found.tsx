import Link from "next/link";

export default function NotFound() {
  return (
    <div className="page prose">
      <p className="kicker">404</p>
      <h1 className="display-line" style={{ fontSize: "4rem" }}>That page is not on the board.</h1>
      <Link className="magenta" href="/" style={{ display: "inline-grid", placeItems: "center" }}>Home</Link>
    </div>
  );
}
