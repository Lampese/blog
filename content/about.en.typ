#import "/typst/blog.typ": *
#site-page(title: "Lampese / 东灯")

I'm Lampese (东灯). I currently work at MoonBit and Lody, and I am the founder of Calculus Singularity.

#html.elem("p", attrs: (class: "profile-elsewhere"))[
  #link("https://github.com/Lampese")[
    #html.elem("img", attrs: (class: "profile-link-icon", src: "/images/icons/github.svg", alt: "", width: "16", height: "16"))
    GitHub #html.elem("span", attrs: ("aria-hidden": "true"))[↗]
  ]
]

= Experience

// Earlier appointments follow https://github.com/Lampese/Lampese.
// The two appointments starting in September 2026 were supplied by the author.
#experience(
  "Loro / Lody", url: "https://loro.dev",
  logos: ("/images/organizations/loro.svg", "/images/organizations/lody.png"),
  description: [
    #link("https://loro.dev")[Loro] is a CRDT library for local-first applications#linebreak()
    #link("https://lody.ai")[Lody] is a workspace for teams to share and use coding agents
  ],
)[
  #experience-position("Developer Intern", from: "2026-09", team: "Lody")
  #experience-position("Algorithm Intern", from: "2024-07", until: "2024-08", team: "Loro")
]

#experience(
  "MoonBit", url: "https://www.moonbitlang.com", logos: ("/images/organizations/moonbit.png",),
  description: [A general-purpose programming language and toolchain, including compiler, runtime, IDE, and build system.],
)[
  #experience-position("Programming Language Tool Development Intern", from: "2026-09")
  #experience-position("AI Intern", from: "2025-12", until: "2026-02")
  #experience-position("Programming Language Tool Development Intern", from: "2025-01", until: "2025-03")
]

#experience(
  "Calculus Singularity", url: "https://calculus-singularity.com", logos: ("/images/organizations/calculus-singularity.png",),
  description: [A startup focused on open source, AI, functional programming, and programming language theory, building SaaS systems and language tooling.],
)[
  #experience-position("Founder / Team Leader", from: "2026-02")
]

#experience(
  "ISCAS PLCT Lab", url: "https://github.com/plctlab", logos: ("/images/organizations/iscas.png",),
  description: [A toolchain team at the Institute of Software, Chinese Academy of Sciences, working on RISC-V compilers, simulators, and language virtual machines.],
)[
  #experience-position("Internship Student Mentor", from: "2024-12", until: "2026-01")
]

#experience(
  "Rustica", url: "https://github.com/rustica-lang", logos: ("/images/organizations/rustica.png",),
  description: [A programming language and runtime for database applications, supporting in-language queries and running WebAssembly on PostgreSQL.],
)[
  #experience-position("Compiler Intern", from: "2024-09", until: "2025-12")
]

= Education

#education(
  "Wenzhou-Kean University", url: "https://www.wku.edu.cn", logo: "/images/organizations/wku.png",
  from: "2024-09", until: "2029-06", note: [(expected; on leave in 2026)],
)

#education(
  "Dongying No. 1 High School", logo: "/images/organizations/dyyz.svg",
  from: "2021-09", until: "2024-06", note: [(NOIP First Prize)],
)
