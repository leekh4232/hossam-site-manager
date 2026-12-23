// 「불편한 점 보내기」 창: 제목과 내용을 받아 GitHub 이슈로 등록함
#pragma once

#include "feedback.h"

#include <QFrame>
#include <QPlainTextEdit>
#include <memory>

// 닫아도 쓰던 글을 파일에 적어 두어, 다시 열거나 앱을 다시 켜도 이어 씀
class FeedbackDialog : public Form {
public:
    explicit FeedbackDialog(QWidget *parent, feedback::Account &account = feedback::appAccount());
    void reject() override;  // Esc 와 창 닫기도 여기로 옴

    const QString about;  // 이슈에 함께 보내는 정보. 화면에 그대로 보임
    QLineEdit *title;
    QPlainTextEdit *body;
    QFrame *login;
    QLabel *code, *status, *who;
    QPushButton *signOutButton, *closeButton, *sendButton;

private:
    struct Outcome {
        enum Kind { Sent, Maybe, Failed } kind;
        feedback::Issue issue;
        QString message;
    };
    void sync();
    void showAccount();
    void send();
    void progressed(const std::optional<feedback::DeviceCode> &state);
    void finished(const Outcome &outcome);
    void endJob();
    void clear();
    bool confirmAgain();
    void openLogin();
    void signOut();
    void closeOrCancel();
    bool stop();
    feedback::Draft draft() const;

    feedback::Account &account;
    std::shared_ptr<feedback::Job> job;  // 진행 중인 보내기
    bool uncertain;
    QString loginUrl;
};
