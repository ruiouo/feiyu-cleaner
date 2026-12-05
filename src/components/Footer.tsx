// ============================================================================
// 底部版权声明组件
// 只显示版权行。原先那块下载渠道提示已经整段删除：
// 里面的链接都是占位 href="#"，指不到任何地方，留着只会误导用户。
// ============================================================================

export function Footer() {
  const currentYear = new Date().getFullYear();

  return (
    <footer className="py-4 px-4 border-t border-[var(--border-color)] bg-[var(--bg-card)]">
      <div className="dashboard-container flex flex-col items-center gap-3">
        <p className="fs-2xs text-[var(--text-muted)]">
          © {currentYear} ruiouo · All rights reserved.
        </p>
      </div>
    </footer>
  );
}

export default Footer;
