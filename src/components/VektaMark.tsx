export function VektaMark({ className }: { className?: string }) {
  return (
    <svg
      viewBox="20 17 88 88"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
      className={className}
    >
      <path d="M25 33H46L73 97H55L25 33Z" fill="#C9C2FF" />
      <path d="M82 33H103L73 97H55L82 33Z" fill="#C4FA5C" />
      <rect x="84" y="25" width="16" height="16" rx="2" fill="#C4FA5C" />
      <rect x="87" y="28" width="10" height="10" fill="#11121A" />
    </svg>
  );
}
