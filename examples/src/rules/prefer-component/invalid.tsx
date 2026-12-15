export function Signup(props: { onSubmit: () => void }) {
  return (
    <form onSubmit={props.onSubmit}>
      {/* expect-next-line: systomic/prefer-component */}
      <input type="email" placeholder="you@example.com" />
      {/* expect-next-line: systomic/prefer-component */}
      <textarea />
      {/* expect-next-line: systomic/prefer-component */}
      <button type="submit">Sign up</button>
      {/* expect-next-line: systomic/prefer-component */}
      <a href="/terms">Terms</a>
    </form>
  );
}
