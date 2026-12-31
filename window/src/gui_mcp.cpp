#include "gui_mcp.h"

#include <QCheckBox>
#include <QMessageBox>

static const QString RESTART = QStringLiteral("이미 열려 있는 Claude Code·Codex 는 새로 시작해야 mallang-site-manager 도구가 보입니다.");

McpDialog::McpDialog(QWidget *parent) : QDialog(parent), command(Backend::mcpCommand()) {
    setWindowTitle("MCP 등록");
    resize(560, 360);
    lay = new QVBoxLayout(this);
    lay->setContentsMargins(20, 18, 20, 18);
    lay->setSpacing(10);
    lay->addWidget(label("Claude Code · Codex에 MCP 등록", "title"));
    QString where = command ? command->join(" ") : QStringLiteral("소스로 실행 중이라 등록하지 않습니다. 설치한 앱에서 등록해 주세요.");
    where_ = colored(QStringLiteral("등록할 명령: %1").arg(where), command ? GRAY : RED);
    lay->addWidget(where_);
    box = new QVBoxLayout;
    box->addWidget(label("설치된 프로그램을 찾는 중입니다.", "muted"));
    lay->addLayout(box);
    lay->addStretch();
    result = colored("", GRAY);
    lay->addWidget(result);
    go = button("등록", [this] { doRegister(); }, "primary");
    go->setEnabled(false);
    lay->addLayout(row({button("닫기", [this] { reject(); }), go}, 0));
    inBackground(this, [] { return Backend::mcpTargets(); }, [this](const McpFound &f) { found(f); },
                 [this](const QString &m) { result->setText(QStringLiteral("찾지 못함: %1").arg(m)); });
}

void McpDialog::found(const McpFound &f) {
    // 등록할 명령은 hsm 이 정함. 창이 먼저 보인 값과 다르면 바꿔 보임
    if (f.command != command) {
        command = f.command;
        where_->setStyleSheet(QStringLiteral("color: %1;").arg(command ? GRAY : RED));
        where_->setText(QStringLiteral("등록할 명령: %1").arg(command ? command->join(" ")
                                                                     : QStringLiteral("소스로 실행 중이라 등록하지 않습니다. 설치한 앱에서 등록해 주세요.")));
    }
    found(f.targets);
}

void McpDialog::found(const QList<McpTarget> &given) {
    targets = given;
    while (box->count()) {
        QWidget *old = box->takeAt(0)->widget();
        old->hide();
        old->deleteLater();
    }
    checks.clear();
    bool any = false, anyEnabled = false;
    for (const McpTarget &t : targets) {
        auto *c = new QCheckBox(t.label);
        bool usable = !t.exe.isEmpty() && t.error.isEmpty();
        c->setChecked(usable);
        c->setEnabled(usable);
        if (!c->isEnabled())
            c->setStyleSheet(QStringLiteral("color: %1;").arg(GRAY));
        checks << c;
        box->addWidget(c);
        box->addWidget(colored(stateText(t), t.error.isEmpty() ? GRAY : RED));
        any = any || !t.exe.isEmpty();
        anyEnabled = anyEnabled || usable;
    }
    go->setEnabled(command && anyEnabled);
    if (!any)
        result->setText("Claude Code와 Codex를 찾지 못했습니다. 설치한 뒤 이 창을 다시 열어 주세요");
}

QString McpDialog::stateText(const McpTarget &t) const {
    if (t.exe.isEmpty())
        return "설치되어 있지 않음 · 설치한 뒤 이 창을 다시 열면 등록할 수 있음";
    if (!t.error.isEmpty())
        return QStringLiteral("%1 · 등록 상태를 읽지 못함: %2").arg(t.exe, t.error);
    if (!t.current)
        return QStringLiteral("%1 · 등록되지 않음").arg(t.exe);
    if (command && *t.current == *command)
        return QStringLiteral("%1 · 이미 등록됨").arg(t.exe);
    return QStringLiteral("%1 · 다른 명령으로 등록됨: %2").arg(t.exe, t.current->join(" "));
}

void McpDialog::doRegister() {
    QList<McpTarget> chosen, same, other, work;
    for (int i = 0; i < targets.size() && i < checks.size(); ++i) {
        if (checks[i]->isChecked())
            chosen << targets[i];
    }
    auto isSame = [this](const McpTarget &t) { return t.current && command && *t.current == *command; };
    for (const McpTarget &t : chosen) {
        if (isSame(t))
            same << t;
        else if (t.current)
            other << t;
    }
    if (!other.isEmpty()) {
        QStringList lines;
        for (const McpTarget &t : other)
            lines << QStringLiteral("%1: %2").arg(t.label, t.current->join(" "));
        QString ask = QStringLiteral("이미 mallang-site-manager 라는 이름으로 다른 명령이 등록되어 있습니다.\n\n%1\n\n지금 실행 중인 앱의 명령으로 바꿀까요?").arg(lines.join("\n"));
        if (QMessageBox::question(this, "MCP 등록", ask) != QMessageBox::Yes)
            return;
    }
    for (const McpTarget &t : chosen) {
        if (!isSame(t))
            work << t;
    }
    go->setEnabled(false);
    result->setText("등록하는 중입니다.");
    QStringList keys;
    for (const McpTarget &t : work)
        keys << t.key;
    auto done = [this, same, work](const QStringList &errors) {
        QStringList lines;
        for (const McpTarget &t : same)
            lines << QStringLiteral("%1: 이미 등록됨").arg(t.label);
        bool failed = false;
        for (int i = 0; i < work.size(); ++i) {
            // hsm 은 실패한 것만 「이름: 오류 한 줄」로 알려 줌
            QString e;
            for (const QString &x : errors) {
                if (x.startsWith(work[i].label + ": "))
                    e = x.mid(work[i].label.size() + 2);
            }
            lines << (e.isEmpty() ? QStringLiteral("%1: 등록함").arg(work[i].label) : QStringLiteral("%1: 실패 · %2").arg(work[i].label, e));
            failed = failed || !e.isEmpty();
        }
        if (!failed && !work.isEmpty())
            lines << RESTART;
        result->setStyleSheet(QStringLiteral("color: %1;").arg(failed ? RED : GREEN));
        result->setText(lines.isEmpty() ? QStringLiteral("고른 대상이 없습니다.") : lines.join("\n"));
        inBackground(this, [] { return Backend::mcpTargets(); }, [this](const McpFound &f) { found(f); }, [](const QString &) {});
    };
    inBackground(this, [keys] { return keys.isEmpty() ? QStringList() : Backend::mcpRegister(keys); }, done, [this](const QString &m) {
        go->setEnabled(true);
        result->setText(QStringLiteral("실패: %1").arg(m));
    });
}
