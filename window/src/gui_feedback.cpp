#include "gui_feedback.h"

#include <QClipboard>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QMessageBox>
#include <QSysInfo>

using namespace feedback;

namespace {
QString link(const QString &url, const QString &text) {
    return QStringLiteral("<a href=\"%1\">%2</a>").arg(escapeHtml(url), escapeHtml(text));
}

QString html(const QString &text) {
    return escapeHtml(text).replace('\n', "<br>");
}

QString maybeNotice() {
    return "이미 등록됐을 수 있습니다. 다시 보내면 같은 이슈가 두 개 생길 수 있으니 먼저 " + link(ISSUES_PAGE, "이슈 목록") +
           "을 확인하세요.";
}
}

FeedbackDialog::FeedbackDialog(QWidget *parent, Account &account)
    : Form(parent), about(QStringLiteral("%1 %2 · %3").arg(TITLE, VERSION, QSysInfo::prettyProductName())), account(account) {
    setWindowTitle("불편한 점 보내기");
    resize(620, 560);
    const Draft saved = loadDraft();
    uncertain = saved.uncertain;

    title = new QLineEdit(saved.title);
    title->setMaxLength(TITLE_MAX);
    title->setPlaceholderText("한 줄로 줄인 제목");
    body = new QPlainTextEdit(saved.body);
    body->setPlaceholderText("무엇을 하다가 어떤 점이 불편했는지 적어 주세요.");
    body->setTabChangesFocus(true);

    login = new QFrame;
    login->setObjectName("card");
    code = label("", "title");
    code->setTextFormat(Qt::PlainText);
    code->setTextInteractionFlags(Qt::TextSelectableByMouse);
    auto *loginLay = new QVBoxLayout(login);
    loginLay->setContentsMargins(14, 12, 14, 12);
    loginLay->addWidget(label("GitHub 로그인이 필요합니다. 브라우저에서 열린 페이지에 이 코드를 입력하고 허용하면 이어서 보냅니다.", "", true));
    auto copy = [this] {
        QGuiApplication::clipboard()->setText(code->text());
        status->setText("코드를 복사했습니다. 브라우저에서 로그인을 마치기를 기다리는 중…");
    };
    loginLay->addLayout(row({code, button("코드 복사", copy), button("브라우저 다시 열기", [this] { openLogin(); })}, 1));
    login->hide();

    status = label("", "", true);
    status->setTextFormat(Qt::RichText);
    status->setOpenExternalLinks(true);
    who = label("", "muted");
    signOutButton = button("로그아웃", [this] { signOut(); });
    signOutButton->hide();
    closeButton = button("닫기", [this] { closeOrCancel(); });
    sendButton = button("전송", [this] { send(); }, "primary");

    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(20, 18, 20, 18);
    lay->setSpacing(10);
    lay->addWidget(label("이 앱의 GitHub 저장소에 공개 이슈로 등록됩니다. 제목과 내용, 보낸 GitHub 계정은 누구나 볼 수 있으니 "
                         "비밀번호나 개인 정보는 적지 마세요.", "", true));
    lay->addWidget(field("제목", title));
    lay->addWidget(field("내용", body), 1);
    lay->addWidget(label("함께 보내는 정보(이것뿐입니다): " + about, "muted", true));
    lay->addWidget(login);
    lay->addWidget(status);
    lay->addLayout(row({who, signOutButton, closeButton, sendButton}, 2));

    connect(title, &QLineEdit::textChanged, this, [this] { sync(); });
    sync();
    showAccount();
    if (uncertain)
        status->setText("지난번에 보낸 글의 결과를 받지 못했습니다. " + maybeNotice());
}

// ---- 화면 상태

void FeedbackDialog::sync() {
    const bool busy = job != nullptr;
    title->setReadOnly(busy);
    body->setReadOnly(busy);
    signOutButton->setEnabled(!busy);
    sendButton->setEnabled(!busy && !title->text().trimmed().isEmpty());
    closeButton->setText(busy ? "취소" : "닫기");
}

void FeedbackDialog::showAccount() {
    inBackground(this, [&account = account] { return account.signedIn(); }, [this](bool on) {
        signOutButton->setVisible(on);
        who->setToolTip(on && !account.saved ? "이 컴퓨터의 자격 증명 저장소를 쓸 수 없어 로그인 정보를 저장하지 않았습니다." : "");
        if (!on)
            who->setText("GitHub 로그인 안 됨 (전송할 때 로그인)");
        else
            who->setText(account.saved ? "GitHub 로그인됨" : "GitHub 로그인됨 (앱을 끄면 로그아웃)");
    }, [](const QString &) {});
}

// ---- 보내기

Draft FeedbackDialog::draft() const {
    return {title->text(), body->toPlainText(), uncertain};
}

void FeedbackDialog::send() {
    if (uncertain && !confirmAgain())
        return;
    job = std::make_shared<Job>();
    const Draft d = draft();
    saveDraft(d);
    status->setText("GitHub 로그인을 확인하는 중…");
    sync();

    // 취소한 뒤에 늦게 온 알림은 버림
    QPointer<QObject> guard(this);
    auto progress = [this, guard, job = job](const std::optional<DeviceCode> &state) {
        detail::toGui(guard, [this, job, state] {
            if (this->job == job)
                progressed(state);
        });
    };
    auto work = [&account = account, job = job, d, about = about, progress]() -> Outcome {
        try {
            return {Outcome::Sent, feedback::send(account, *job, d, about, progress), {}};
        } catch (const MaybeRegistered &e) {
            return {Outcome::Maybe, {}, QString::fromUtf8(e.what())};
        } catch (const FeedbackError &e) {
            return {Outcome::Failed, {}, QString::fromUtf8(e.what())};
        } catch (...) {
            // 예상하지 못한 오류의 글에는 토큰이 섞일 수 있어 내용을 보이지 않음
            if (job->posting())
                return {Outcome::Maybe, {}, "보내는 중에 예상하지 못한 오류가 났습니다."};
            return {Outcome::Failed, {}, "예상하지 못한 오류로 보내지 못했습니다."};
        }
    };
    inBackground(this, work, [this, job = job](const Outcome &outcome) {
        if (this->job == job)
            finished(outcome);
    }, [](const QString &) {});
}

void FeedbackDialog::progressed(const std::optional<DeviceCode> &state) {
    login->setVisible(state.has_value());
    closeButton->setEnabled(state.has_value());  // 보내기 시작한 뒤에는 취소할 수 없음
    if (!state) {
        status->setText("GitHub에 보내는 중…");
        return;
    }
    code->setText(state->userCode);
    loginUrl = state->url;
    status->setText("브라우저에서 로그인을 마치기를 기다리는 중…");
    openLogin();
}

void FeedbackDialog::finished(const Outcome &outcome) {
    endJob();
    switch (outcome.kind) {
    case Outcome::Sent:
        clear();
        status->setText("보냈습니다. " + link(outcome.issue.url, QStringLiteral("이슈 #%1 보기").arg(outcome.issue.number)));
        break;
    case Outcome::Maybe:
        uncertain = true;
        status->setText(html(outcome.message) + " " + maybeNotice());
        break;
    case Outcome::Failed:
        status->setText(html(outcome.message) + "<br>쓴 글은 그대로 있습니다.");
        break;
    }
}

void FeedbackDialog::endJob() {
    job.reset();
    login->hide();
    closeButton->setEnabled(true);
    sync();
    showAccount();
}

void FeedbackDialog::clear() {
    uncertain = false;
    title->clear();
    body->clear();
    saveDraft(draft());
}

// 앞서 보낸 글이 등록됐는지 모를 때, 그래도 다시 보낼지 물음
bool FeedbackDialog::confirmAgain() {
    QMessageBox box(QMessageBox::Warning, windowTitle(), "앞서 보낸 글이 이미 등록됐을 수 있습니다.", QMessageBox::NoButton, this);
    box.setInformativeText("다시 보내면 같은 이슈가 두 개 생길 수 있습니다. 이슈 목록에서 먼저 확인하세요.");
    QPushButton *page = box.addButton("이슈 목록 보기", QMessageBox::AcceptRole);
    QPushButton *again = box.addButton("다시 보내기", QMessageBox::DestructiveRole);
    QPushButton *erase = box.addButton("등록됐으니 글 지우기", QMessageBox::DestructiveRole);
    QPushButton *cancel = box.addButton("취소", QMessageBox::RejectRole);
    box.setDefaultButton(page);
    box.setEscapeButton(cancel);
    box.exec();
    if (box.clickedButton() == page) {
        QDesktopServices::openUrl(QUrl(ISSUES_PAGE));
    } else if (box.clickedButton() == erase) {
        clear();
        status->clear();
    }
    return box.clickedButton() == again;
}

// ---- 로그인

void FeedbackDialog::openLogin() {
    QDesktopServices::openUrl(QUrl(loginUrl));
}

void FeedbackDialog::signOut() {
    auto done = [this](const QString &message) {
        showAccount();
        status->setText(message + " 앱에 준 허용까지 거두려면 " + link(REVOKE_PAGE, "GitHub 설정") + "에서 해제하세요.");
    };
    inBackground(this, [&account = account] { account.signOut(); }, [done] { done("이 컴퓨터의 로그인 정보를 지웠습니다."); },
                 [done](const QString &) { done("이 컴퓨터의 자격 증명 저장소에서 로그인 정보를 지우지 못했습니다."); });
}

// ---- 취소와 닫기

// 진행 중인 보내기를 취소하고 쓰던 글을 남김. 이미 보내기 시작했으면 아무것도 바꾸지 않고 false
bool FeedbackDialog::stop() {
    if (job) {
        if (!job->cancel())
            return false;  // 글은 보내기 직전에 「등록됐는지 모름」으로 적어 두었음
        endJob();
    }
    saveDraft(draft());
    return true;
}

void FeedbackDialog::closeOrCancel() {
    if (!job)
        reject();
    else if (stop())
        status->setText("취소했습니다. 쓴 글은 그대로 있습니다.");
}

void FeedbackDialog::reject() {
    if (stop())
        Form::reject();
    else
        status->setText("이미 GitHub에 보내는 중입니다. 결과를 받은 뒤에 닫을 수 있습니다.");
}
